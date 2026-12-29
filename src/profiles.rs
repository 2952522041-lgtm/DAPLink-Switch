use crate::{config::address, files};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Profile {
    pub name: String,
    pub id: String,
    #[serde(default)]
    pub built_in: bool,
}

pub fn defaults() -> Vec<Profile> {
    [
        ("Trident", "1af12ab4"),
        ("Central", "375f0497"),
        ("Tele", "1af12ab7"),
    ]
    .into_iter()
    .map(|(n, id)| Profile {
        name: n.into(),
        id: id.into(),
        built_in: true,
    })
    .collect()
}

fn append(all: &mut Vec<Profile>, name: &str, id: &str, existing: bool) -> Result<()> {
    let name = name.trim();
    let id = address(id)?;
    ensure!(
        (1..=20).contains(&name.chars().count())
            && name.chars().all(|c| c.is_alphanumeric()
                || " ._-".contains(c)
                || (existing
                    && cfg!(target_os = "macos")
                    && !c.is_control()
                    && !matches!(c, '$' | '\u{2028}' | '\u{2029}'))),
        "名称限 1–20 个字，可用中文、字母、数字、空格、点、下划线和短横线。"
    );
    ensure!(all.len() < 100, "最多保存 100 个地址。");
    let key = name.to_lowercase();
    ensure!(
        !all.iter()
            .any(|p| p.name.to_lowercase() == key || p.id == id),
        "名称或地址已存在。"
    );
    if !existing {
        ensure!(
            !name.bytes().all(|b| b.is_ascii_digit())
                && address(name).is_err()
                && !matches!(
                    key.as_str(),
                    "." | ".."
                        | "-"
                        | "u"
                        | "q"
                        | "quit"
                        | "set"
                        | "gui"
                        | "add"
                        | "list"
                        | "menu"
                        | "tui"
                        | "status"
                        | "remove"
                        | "undo"
                        | "restart"
                        | "cycle"
                        | "help"
                        | "install"
                        | "uninstall"
                        | "version"
                )
                && !name.starts_with('-'),
            "请用容易区分的名称，避免命令、序号或 8 位 ID。"
        );
    }
    all.push(Profile {
        name: name.into(),
        id,
        built_in: false,
    });
    Ok(())
}

pub fn load(home: &Path) -> Result<Vec<Profile>> {
    let path = home.join("favorites.json");
    let mut all = defaults();
    if path.try_exists()? {
        let raw = files::read(&path, None, 65536)?;
        let entries: Vec<Profile> =
            serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw))
                .with_context(|| format!("无法解析 {}", path.display()))?;
        for p in entries {
            append(&mut all, &p.name, &p.id, true)?;
        }
    }
    Ok(all)
}

pub fn choose<'a>(all: &'a [Profile], name: &str) -> Result<&'a Profile> {
    let key = name.to_lowercase();
    if !name.starts_with('0') && name.len() <= 3 && name.bytes().all(|b| b.is_ascii_digit()) {
        if let Some(p) = name
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| all.get(i))
        {
            return Ok(p);
        }
    }
    let mut matches = all
        .iter()
        .filter(|x| x.id == key || x.name.to_lowercase() == key);
    let p = matches
        .next()
        .context("目标未保存，请用 dap list 查看或用 dap add 添加。")?;
    ensure!(matches.next().is_none(), "名称与地址冲突，请使用序号。");
    Ok(p)
}

pub fn edit(home: &Path, name: &str, add: Option<&str>) -> Result<()> {
    let mut all = load(home).context("自定义列表异常，已保留原文件。")?;
    if let Some(id) = add {
        append(&mut all, name, id, false)?;
    } else {
        let p = choose(&all, name)?;
        ensure!(!p.built_in, "只能删除自定义地址。");
        let id = p.id.clone();
        all.retain(|p| p.id != id);
    }
    all.retain(|p| !p.built_in);
    files::save(
        &home.join("favorites.json"),
        &serde_json::to_vec_pretty(&all)?,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_and_new_profiles() {
        let home = tempfile::tempdir().unwrap();
        let p = home.path();
        std::fs::write(
            p.join("favorites.json"),
            "\u{feff}[{\"Name\":\"旧 地址\",\"Id\":\"123456AB\",\"BuiltIn\":true}]",
        )
        .unwrap();
        edit(p, "云台", Some("1111AAAA")).unwrap();
        let entries = load(p).unwrap();
        assert!(!choose(&entries, "123456ab").unwrap().built_in);
        assert_eq!(choose(&entries, "5").unwrap().id, "1111aaaa");
        assert_eq!(choose(&entries, "cENTRAL").unwrap().id, "375f0497");
        assert!(edit(p, "2", None).is_err());
        assert!(edit(p, "备份", Some("1111AAAA")).is_err());
        assert!(edit(p, "tele", Some("2222bbbb")).is_err());
        assert!(edit(p, "undo", Some("2222bbbb")).is_err());
        edit(p, "云台", None).unwrap();
        assert_eq!(load(p).unwrap().len(), 4);
    }
    #[test]
    fn do_not_overwrite_corrupt_favorites() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("favorites.json");
        std::fs::write(&path, "bad").unwrap();
        assert!(edit(home.path(), "abc", Some("01020304")).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"bad");
    }
}
