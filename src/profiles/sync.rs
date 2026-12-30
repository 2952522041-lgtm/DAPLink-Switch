//! Manual, one-way synchronization. Download first, lock only for the local commit.
mod github;

use super::{parse, storage::Snapshot, Profile, Source, Store, Subscription, UpdateMethod};
use crate::files;
use anyhow::{ensure, Context, Result};
use std::{fs, path::Path};

pub use github::Unavailable;

// Limit the surrounding Markdown independently of the 64 KiB profile list.
pub const MAX_INPUT: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apply,
    Preview,
    Rollback,
}

#[derive(Debug)]
pub struct Report {
    pub message: String,
    pub source: String,
    pub update_method: UpdateMethod,
    pub changed: bool,
    pub changes: Vec<String>,
}

pub fn run(home: &Path, mode: Mode) -> Result<Report> {
    run_with(&Store::new(home), mode, github::get)
}

pub struct Candidate {
    source: Subscription,
    method: UpdateMethod,
    payload: String,
    entries: Vec<Profile>,
}

pub fn download(home: &Path) -> Result<Candidate> {
    fetch_issue(&Store::new(home), github::get)
}

fn run_with(
    store: &Store,
    mode: Mode,
    fetch: impl FnOnce(&Subscription) -> Result<Vec<u8>>,
) -> Result<Report> {
    if mode == Mode::Rollback {
        return rollback(store);
    }
    apply(store, fetch_issue(store, fetch)?, mode == Mode::Preview)
}

fn fetch_issue(
    store: &Store,
    fetch: impl FnOnce(&Subscription) -> Result<Vec<u8>>,
) -> Result<Candidate> {
    let source = store.subscription(false)?;
    let bytes = fetch(&source)?;
    validate(source, UpdateMethod::Github, github::payload(&bytes)?)
}

pub fn import(store: &Store, source: Subscription, text: &str, preview: bool) -> Result<Report> {
    ensure!(text.len() <= MAX_INPUT, "导入内容超过 1 MiB。");
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let payload = github::toml_block(&text)?.unwrap_or(text);
    let candidate = validate(source, UpdateMethod::Manual, payload)?;
    apply(store, candidate, preview)
}

fn validate(source: Subscription, method: UpdateMethod, payload: String) -> Result<Candidate> {
    let entries = parse(payload.as_bytes(), Source::Shared).context("共享 profile 校验失败。")?;
    ensure!(!entries.is_empty(), "共享清单为空，已取消更新。");

    Ok(Candidate {
        source,
        method,
        payload,
        entries,
    })
}

pub fn apply(store: &Store, candidate: Candidate, preview: bool) -> Result<Report> {
    let Candidate {
        source,
        method,
        payload,
        entries,
    } = candidate;
    if !preview {
        store.subscription(true)?;
    }
    let _lock = if preview {
        None
    } else {
        Some(files::session_lock(store.home)?)
    };
    ensure!(
        store.subscription(false)? == source,
        "订阅源已变化，请重新同步。"
    );
    let current = Snapshot::read(&store.shared).context("无法读取当前共享缓存。")?;
    let origin = source.to_string();
    let switched = current
        .origin
        .as_ref()
        .is_none_or(|s| !s.eq_ignore_ascii_case(&origin));
    let changed = switched || current.entries != entries;
    let mut changes = diff(&current.entries, &entries);
    if switched {
        if let Some(old) = &current.origin {
            changes.insert(0, format!("订阅源 {old} → {origin}"));
        }
    }

    if !preview {
        let raw = Snapshot::encode(&source, method, &payload);
        if !switched && changed {
            files::replace(&store.backup, &current.raw).context("无法备份上一版共享配置。")?;
        }
        files::replace(&store.shared, &raw).context("无法保存共享配置。")?;
        if switched && store.backup.try_exists()? {
            fs::remove_file(&store.backup).context("新来源已生效，无法移除旧来源备份。")?;
        }
    }
    let action = match (method, preview) {
        (UpdateMethod::Github, true) => "预览",
        (UpdateMethod::Github, false) => "同步完成",
        (UpdateMethod::Manual, true) => "手动导入预览",
        (UpdateMethod::Manual, false) => "手动导入完成",
    };
    let summary = if changed {
        format!("{} 项变更", changes.len())
    } else {
        "无变化".into()
    };
    Ok(Report {
        message: format!(
            "{action} · {origin} · {summary}，共 {} 个共享 profile。",
            entries.len()
        ),
        source: origin,
        update_method: method,
        changed: changed && !preview,
        changes,
    })
}

fn rollback(store: &Store) -> Result<Report> {
    ensure!(store.backup.try_exists()?, "没有可回滚的共享配置。");
    let _lock = files::session_lock(store.home)?;
    let current = Snapshot::read(&store.shared)?;
    let previous = Snapshot::read(&store.backup)?;
    let origin = previous.origin.context("没有可回滚的共享配置。")?;
    let update_method = previous.update_method.context("缺少备份的更新方式。")?;
    ensure!(
        !previous.entries.is_empty()
            && current
                .origin
                .as_ref()
                .is_some_and(|s| s.eq_ignore_ascii_case(&origin)),
        "备份无效或来自其他订阅源，已取消回滚。"
    );
    let changes = diff(&current.entries, &previous.entries);
    files::replace(&store.shared, &previous.raw)?;
    fs::remove_file(&store.backup).context("共享清单已恢复，无法移除旧备份。")?;
    Ok(Report {
        message: format!(
            "已恢复 {origin} 上一版共享配置，共 {} 项。",
            previous.entries.len()
        ),
        source: origin,
        update_method,
        changed: true,
        changes,
    })
}

fn describe(p: &Profile) -> String {
    format!(
        "{} {} {} {} {}",
        p.id, p.name, p.address, p.rate, p.description
    )
    .trim_end()
    .to_owned()
}

// Match identical occurrences first. Pair the remaining same-ID records only
// for display; the actual update always replaces the complete ordered list.
fn diff(old: &[Profile], new: &[Profile]) -> Vec<String> {
    let mut removed: Vec<_> = old.iter().collect();
    let mut added = Vec::new();
    for p in new {
        if let Some(i) = removed.iter().position(|q| {
            q.id == p.id
                && q.name == p.name
                && q.description == p.description
                && q.address == p.address
                && q.rate == p.rate
        }) {
            removed.remove(i);
        } else {
            added.push(p);
        }
    }
    let mut changes = Vec::new();
    for p in added {
        if let Some(i) = removed.iter().position(|q| q.id == p.id) {
            changes.push(format!(
                "~ {} → {}",
                describe(removed.remove(i)),
                describe(p)
            ));
        } else {
            changes.push(format!("+ {}", describe(p)));
        }
    }
    changes.extend(removed.into_iter().map(|p| format!("- {}", describe(p))));
    if changes.is_empty() && old != new {
        changes.push("共享清单顺序已变化".into());
    }
    changes
}

#[cfg(test)]
mod tests;
