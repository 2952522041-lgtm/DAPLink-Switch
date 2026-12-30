use super::{clean, Options};
use crate::profiles::{sync, Source, Store};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{
    io::{self, IsTerminal, Read},
    path::{Path, PathBuf},
};

fn import_stdin(home: &Path, preview: bool) -> Result<sync::Report> {
    let input = io::stdin();
    ensure!(
        !input.is_terminal(),
        "请使用管道或文件重定向，如 dap sync --stdin < profiles.toml。直接粘贴请运行 dap tui 并按 P。"
    );
    let store = Store::new(home);
    let source = store.subscription(false)?;
    let mut bytes = Vec::new();
    input
        .lock()
        .take(sync::MAX_INPUT as u64 + 1)
        .read_to_end(&mut bytes)
        .context("无法读取标准输入。")?;
    let text = std::str::from_utf8(&bytes).context("请提供 UTF-8 编码的共享清单。")?;
    sync::import(&store, source, text, preview)
}

fn import_hint(preview: bool) -> String {
    let flag = if preview { " --dry-run" } else { "" };
    let mut hint = format!(
        "请打开链接，复制「共享 Profile」下的完整 TOML 代码块。导入会替换整个共享清单。\n\
         从文件读取可用 dap sync --stdin{flag} < profiles.toml\n\
         PowerShell 7 可用 Get-Clipboard -Raw | dap sync --stdin{flag}"
    );
    if !preview {
        hint.push_str("\n也可运行 dap tui，按 P 后粘贴。");
    }
    hint
}

fn json_paths(paths: &[(PathBuf, &str)]) -> Vec<serde_json::Value> {
    paths
        .iter()
        .map(|(path, description)| json!({"Path":path,"Description":description}))
        .collect()
}

impl Options {
    pub(super) fn config(&self, home: &Path) -> Result<u8> {
        let store = Store::new(home);
        let paths = [
            (home.to_owned(), "当前用户的数据目录"),
            (store.config.clone(), "程序设置和 GitHub 订阅源"),
            (home.join("profiles"), "所有探针共用的 profile 目录"),
            (store.local.clone(), "手动编辑的本地清单"),
            (store.shared.clone(), "共享缓存，手动修改可能被同步覆盖"),
            (home.join("profiles").join("backups"), "共享配置回滚目录"),
            (
                store.backup.clone(),
                "上一版共享清单，用 dap sync --rollback 恢复",
            ),
            (home.join("backups"), "各探针原始 CONF.TXT 和撤销记录"),
        ];
        if !self.json {
            println!("DAPLink Switch 配置");
            for (path, description) in &paths {
                println!(
                    "  {}\n    {description}",
                    clean(&path.display().to_string())
                );
            }
        }
        // Keep paths discoverable even when a file needs repair.
        let result = store
            .init()
            .and_then(|changed| Ok((changed, store.load()?)));
        let (changed, catalog) = match result {
            Err(e) if self.json => {
                println!(
                    "{}",
                    json!({"Ok":false,"Message":format!("{e:#}"),"Path":store.config,
                    "Paths":json_paths(&paths),"State":null})
                );
                return Ok(2);
            }
            other => other?,
        };
        let local = catalog
            .profiles
            .iter()
            .filter(|p| p.source == Source::Local)
            .count();
        let shared = catalog.profiles.len() - local;
        if self.json {
            println!(
                "{}",
                json!({
                    "Ok":true, "Changed":changed, "Path":store.config, "Paths":json_paths(&paths),
                    "Subscription":catalog.subscription, "CacheSource":catalog.origin, "SyncedAt":catalog.synced_at,
                    "UpdateMethod":catalog.update_method,
                    "LocalCount":local, "SharedCount":shared, "RadioVerified":false, "State":null
                })
            );
        } else {
            let label = if catalog.subscription == Default::default() {
                "默认"
            } else {
                "自定义"
            };
            println!("\n订阅源    {}（{label}）", catalog.subscription);
            if let Some(origin) = catalog.origin {
                println!("缓存订阅  {origin}");
            }
            if let Some(method) = catalog.update_method {
                println!("更新方式  {}", method.label());
            }
            println!(
                "更新时间  {}",
                catalog.synced_at.as_deref().unwrap_or("尚未同步")
            );
            println!("本地 {local} 项    共享 {shared} 项");
        }
        Ok(0)
    }

    pub(super) fn sync(&self, home: &Path, args: super::args::SyncArgs) -> Result<u8> {
        let mode = if args.rollback {
            sync::Mode::Rollback
        } else if args.dry_run {
            sync::Mode::Preview
        } else {
            sync::Mode::Apply
        };
        let result = if args.stdin {
            import_stdin(home, args.dry_run)
        } else {
            sync::run(home, mode)
        };
        let report = match result {
            Ok(report) => report,
            Err(err) => {
                let Some(failure) = err.downcast_ref::<sync::Unavailable>() else {
                    return Err(err);
                };
                let url = failure.subscription.url();
                let hint = import_hint(args.dry_run);
                if self.json {
                    println!(
                        "{}",
                        json!({"Ok":false, "Message":format!("{err:#}"),
                        "IssueUrl":url, "Hint":hint, "DryRun":args.dry_run, "State":null})
                    );
                } else {
                    super::print_error(&format!("{err:#}"));
                    eprintln!("{url}\n{hint}");
                }
                return Ok(2);
            }
        };
        if self.json {
            println!(
                "{}",
                json!({"Ok":true,"Changed":report.changed,"Message":report.message,
                "Source":report.source,"UpdateMethod":report.update_method,
                "Changes":report.changes,"DryRun":args.dry_run,
                "RadioVerified":false,"State":null})
            );
        } else {
            for change in report.changes {
                println!("  {}", clean(&change));
            }
            println!("{}", report.message);
        }
        Ok(0)
    }
}
