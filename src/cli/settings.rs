use super::{clean, Options};
use crate::profiles::{sync, Source, Store};
use anyhow::Result;
use serde_json::json;
use std::path::{Path, PathBuf};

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
                println!("缓存来源  {origin}");
            }
            println!(
                "上次同步  {}",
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
        let report = sync::run(home, mode)?;
        if self.json {
            println!(
                "{}",
                json!({"Ok":true,"Changed":report.changed,"Message":report.message,
                "Source":report.source,"Changes":report.changes,"DryRun":args.dry_run,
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
