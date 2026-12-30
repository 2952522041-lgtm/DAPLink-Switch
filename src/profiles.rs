use crate::{config, files};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const TEMPLATE: &str = r#"# 自定义 profile。每项使用一段 [[profiles]]，复制下方示例并取消注释。
# 内置 trident、central、tele 只读，均为 2M。
# rate 可用 2M、1M、500K、125K 或 keep（保留设备当前速率）。
# 修改后重新运行 dap status，或在界面中刷新。

# [[profiles]]
# id = "bench"
# name = "调试台"
# description = "实验室备用板"
# address = "0123abcd"
# rate = "keep"
"#;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all(serialize = "PascalCase"), deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub address: String,
    pub rate: String,
    #[serde(skip_deserializing)]
    pub built_in: bool,
}

impl Profile {
    pub fn fixed_rate(&self) -> Option<&str> {
        (self.rate != "keep").then_some(&self.rate)
    }
    pub fn label(&self) -> String {
        let rate = self.fixed_rate().unwrap_or("保持原速率");
        let description = if self.description.is_empty() {
            String::new()
        } else {
            format!("  ·  {}", self.description)
        };
        format!(
            "{}  [{}]  {}  {rate}{description}",
            self.name, self.id, self.address
        )
    }
}

pub fn defaults() -> Vec<Profile> {
    [
        ("Trident", "1af12ab4"),
        ("Central", "375f0497"),
        ("Tele", "1af12ab7"),
    ]
    .into_iter()
    .map(|(name, address)| Profile {
        id: name.to_ascii_lowercase(),
        name: name.into(),
        description: String::new(),
        address: address.into(),
        rate: "2M".into(),
        built_in: true,
    })
    .collect()
}

pub fn init(home: &Path) -> Result<(PathBuf, bool)> {
    let path = home.join("config.toml");
    let create = !path.try_exists()?;
    if create {
        files::save(&path, TEMPLATE.as_bytes())?;
    }
    Ok((path, create))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default)]
    profiles: Vec<toml::Table>,
}

pub fn load(home: &Path) -> Result<Vec<Profile>> {
    let path = home.join("config.toml");
    if !path.try_exists()? {
        return Ok(defaults());
    }
    let raw = files::read(&path, None, 65536)?;
    parse(&raw).with_context(|| format!("请检查 {}", path.display()))
}

fn parse(raw: &[u8]) -> Result<Vec<Profile>> {
    let settings: Settings = toml::from_slice(raw)?;
    let mut all = defaults();
    ensure!(
        all.len() + settings.profiles.len() <= 100,
        "含内置项最多保存 100 个 profile。"
    );
    for (i, table) in settings.profiles.into_iter().enumerate() {
        let mut p: Profile = table
            .try_into()
            .with_context(|| format!("第 {} 个自定义 profile 格式有误", i + 1))?;
        p.id.make_ascii_lowercase();
        ensure!(
            (1..=32).contains(&p.id.len())
                && p.id.as_bytes()[0].is_ascii_alphabetic()
                && p.id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            "第 {} 个 profile 的 ID 需用英文字母开头，限 1–32 位字母、数字、短横线和下划线。",
            i + 1
        );
        ensure!(
            !p.name.trim().is_empty()
                && p.name.chars().count() <= 40
                && p.description.chars().count() <= 200
                && [&p.name, &p.description]
                    .iter()
                    .all(|s| crate::cli::clean(s) == **s),
            "{} 的名称限 1–40 字，说明限 200 字，均须为单行可显示文本。",
            p.id
        );
        p.address =
            config::address(&p.address).with_context(|| format!("{} 的 address 无效", p.id))?;
        ensure!(
            p.rate == "keep" || config::known_rate(&p.rate),
            "{} 的 rate 仅支持 2M、1M、500K、125K 或 keep。",
            p.id
        );
        ensure!(
            !all.iter().any(|old| old.id == p.id),
            "profile ID {} 重复。",
            p.id
        );
        ensure!(
            !all.iter()
                .any(|old| old.address == p.address && old.rate == p.rate),
            "地址 {} 和速率 {} 的组合重复。",
            p.address,
            p.rate
        );
        all.push(p);
    }
    Ok(all)
}

pub fn choose<'a>(profiles: &'a [Profile], id: &str) -> Result<&'a Profile> {
    profiles
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id))
        .context("找不到指定的 profile ID，请用 dap list 查看。")
}

pub fn current<'a>(profiles: &'a [Profile], address: &str, rate: &str) -> Option<&'a Profile> {
    let mut same = profiles.iter().filter(|p| p.address == address);
    same.clone()
        .find(|p| p.fixed_rate() == Some(rate))
        .or_else(|| same.find(|p| p.fixed_rate().is_none()))
}

#[cfg(test)]
mod tests {
    use super::*;
    const ENTRY: &str = r#"[[profiles]]
id="bench"
name="调试台"
address="1AF12AB4"
rate="keep"
"#;
    #[test]
    fn exact_matches_override_keep_and_only_ids_select() {
        let raw = format!(
            "{}{}",
            ENTRY,
            ENTRY.replace("bench", "slow").replace("keep", "500K")
        );
        let all = parse(raw.as_bytes()).unwrap();
        for (rate, id) in [
            ("2M", "trident"),
            ("500K", "slow"),
            ("unknown", "bench"),
            ("", "bench"),
        ] {
            assert_eq!(current(&all, "1af12ab4", rate).unwrap().id, id);
        }
        assert!(current(&all, "00000000", "2M").is_none());
        for arg in ["1", "调试台", "1af12ab4"] {
            assert!(choose(&all, arg).is_err());
        }
        assert_eq!(choose(&all, "Bench").unwrap().description, "");
        assert_eq!(parse(TEMPLATE.as_bytes()).unwrap(), defaults());
    }
    #[test]
    fn invalid_profile_stops_loading_the_whole_list() {
        for bad in [
            ENTRY.replace("bench", "CENTRAL"),
            ENTRY.replace("keep", "2M"),
            ENTRY.replace("keep", "3M"),
            ENTRY.replace("bench", "../test"),
            ENTRY.replace("1AF12AB4", "123"),
            ENTRY.replace("name", "typo"),
            format!("{ENTRY}built_in = true"),
            format!("{ENTRY}description = \"a\\nb\""),
            format!("{ENTRY}{ENTRY}"),
            "profile = []".into(),
            "profiles = [[1]]".into(),
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
