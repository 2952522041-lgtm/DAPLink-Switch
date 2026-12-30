//! Config migration and local snapshots. Network access belongs only to sync.
use super::{parse, Profile, Source, MAX_BYTES};
use crate::files;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
    time::SystemTime,
};

const SETTINGS: &str = r#"# GitHub 公开 Issue。取消注释可以覆盖默认订阅源。
# [sync]
# repo = "trident-rm/DAPLink-Switch"
# issue = 1
"#;

const LOCAL: &str = r#"# 本地 profile。复制示例并取消注释，每项使用一段 [[profiles]]。
# rate 可用 2M、1M、500K、125K 或 keep（保留设备当前速率）。
# 保存后运行 dap list 查看。重名时可用 TUI 逐行选择。

# [[profiles]]
# id = "bench"
# name = "调试台"
# description = "实验室备用板"
# address = "0123abcd"
# rate = "keep"
"#;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all(serialize = "PascalCase"))]
pub struct Subscription {
    pub repo: String,
    pub issue: u64,
}

impl Default for Subscription {
    fn default() -> Self {
        Self {
            repo: "trident-rm/DAPLink-Switch".into(),
            issue: 1,
        }
    }
}

impl fmt::Display for Subscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.repo, self.issue)
    }
}

impl Subscription {
    pub fn url(&self) -> String {
        format!("https://github.com/{}/issues/{}", self.repo, self.issue)
    }

    fn validate(&self) -> Result<()> {
        let valid = |s: &str| {
            !matches!(s, "" | "." | "..")
                && s.len() <= 100
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        };
        ensure!(
            self.repo
                .split_once('/')
                .is_some_and(|(owner, name)| valid(owner) && valid(name)),
            "sync.repo 应为 owner/repo。"
        );
        ensure!(self.issue > 0, "sync.issue 应为正整数。");
        Ok(())
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default)]
    sync: Subscription,
}

// The first comment travels with the snapshot, including on rollback. The
// payload below it has exactly the same TOML schema as local.toml.
const CACHE_LIMIT: usize = MAX_BYTES + 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMethod {
    Github,
    Manual,
}

impl UpdateMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Github => "GitHub 同步",
            Self::Manual => "手动导入",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Github => "# dap-sync ",
            Self::Manual => "# dap-import ",
        }
    }
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub raw: Vec<u8>,
    pub entries: Vec<Profile>,
    pub origin: Option<String>,
    pub update_method: Option<UpdateMethod>,
    pub synced_at: Option<String>,
}

impl Snapshot {
    pub fn read(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let raw = files::read(path, None, CACHE_LIMIT)?;
        let text = std::str::from_utf8(&raw)?;
        let mut origin = None;
        let mut synced_at = None;
        let update_method = [UpdateMethod::Github, UpdateMethod::Manual]
            .into_iter()
            .find(|method| text.starts_with(method.prefix()));
        let payload = if let Some(method) = update_method {
            let header = &text[method.prefix().len()..];
            let (line, payload) = header.split_once('\n').context("共享缓存缺少正文。")?;
            let (source, stamp) = line
                .trim_end()
                .split_once(' ')
                .context("共享缓存头格式有误。")?;
            let (repo, number) = source.split_once('#').context("共享缓存来源有误。")?;
            Subscription {
                repo: repo.into(),
                issue: number.parse()?,
            }
            .validate()?;
            humantime::parse_rfc3339(stamp)?;
            origin = Some(source.into());
            synced_at = Some(stamp.into());
            payload
        } else {
            text
        };
        let entries = parse(payload.as_bytes(), Source::Shared)?;
        Ok(Self {
            raw,
            entries,
            origin,
            update_method,
            synced_at,
        })
    }

    pub fn encode(source: &Subscription, method: UpdateMethod, payload: &str) -> Vec<u8> {
        let stamp = humantime::format_rfc3339_seconds(SystemTime::now());
        format!("{}{source} {stamp}\n{payload}", method.prefix()).into_bytes()
    }
}

pub struct Catalog {
    pub profiles: Vec<Profile>,
    pub subscription: Subscription,
    pub origin: Option<String>,
    pub update_method: Option<UpdateMethod>,
    pub synced_at: Option<String>,
}

pub struct Store<'a> {
    pub home: &'a Path,
    pub config: PathBuf,
    pub local: PathBuf,
    pub shared: PathBuf,
    pub backup: PathBuf,
}

impl<'a> Store<'a> {
    pub fn new(home: &'a Path) -> Self {
        let dir = home.join("profiles");
        Self {
            home,
            config: home.join("config.toml"),
            local: dir.join("local.toml"),
            shared: dir.join("shared.toml"),
            backup: dir.join("backups").join("shared.toml"),
        }
    }

    fn settings(&self, migrate: bool) -> Result<(Subscription, bool)> {
        if !self.config.try_exists()? {
            return Ok((Subscription::default(), false));
        }
        let raw = files::read(&self.config, None, MAX_BYTES)?;
        let table: toml::Table = toml::from_slice(&raw)?;
        if table.contains_key("profiles") {
            ensure!(
                table.len() == 1,
                "请将 [[profiles]] 移至 {}，主配置仅保存程序设置。",
                self.local.display()
            );
            parse(&raw, Source::Local)?;
            if migrate {
                self.migrate(&raw)?;
            }
            return Ok((Subscription::default(), migrate));
        }
        let settings: Settings = table.try_into()?;
        settings.sync.validate()?;
        Ok((settings.sync, false))
    }

    fn migrate(&self, raw: &[u8]) -> Result<()> {
        let _lock = files::session_lock(self.home)?;
        let backup = self.home.join("config.toml.bak");
        ensure!(
            !self.local.try_exists()? && !backup.try_exists()?,
            "迁移目标 {} 或 {} 已存在。已保留原文件，请手动迁移。",
            self.local.display(),
            backup.display()
        );
        // v3.0.1 accepted only a list, so copying its original bytes preserves
        // all comments, duplicate records, ordering and line endings.
        files::save(&backup, raw)?;
        files::save(&self.local, raw)?;
        ensure!(
            files::read(&self.config, None, MAX_BYTES)? == raw,
            "迁移期间主配置发生变化，已保留文件，请手动核对。"
        );
        files::replace(&self.config, SETTINGS.as_bytes())
    }

    pub fn init(&self) -> Result<bool> {
        let (_, mut changed) = self
            .settings(true)
            .with_context(|| format!("请检查 {}", self.config.display()))?;
        for (path, template) in [(&self.config, SETTINGS), (&self.local, LOCAL)] {
            if !path.try_exists()? {
                files::save(path, template.as_bytes())?;
                changed = true;
            }
        }
        Ok(changed)
    }

    pub fn subscription(&self, migrate: bool) -> Result<Subscription> {
        Ok(self
            .settings(migrate)
            .with_context(|| format!("请检查 {}", self.config.display()))?
            .0)
    }

    pub fn load(&self) -> Result<Catalog> {
        let subscription = self.subscription(true)?;
        let shared = Snapshot::read(&self.shared)
            .with_context(|| format!("请检查 {}", self.shared.display()))?;
        let mut profiles = shared.entries;
        if self.local.try_exists()? {
            let raw = files::read(&self.local, None, MAX_BYTES)?;
            profiles.extend(
                parse(&raw, Source::Local)
                    .with_context(|| format!("请检查 {}", self.local.display()))?,
            );
        }
        Ok(Catalog {
            profiles,
            subscription,
            origin: shared.origin,
            update_method: shared.update_method,
            synced_at: shared.synced_at,
        })
    }
}
