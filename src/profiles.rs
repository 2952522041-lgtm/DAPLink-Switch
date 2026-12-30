//! A profile's position identifies a row within a snapshot. IDs are user-facing selectors.
mod storage;
pub mod sync;

use crate::config;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
pub use storage::{Store, Subscription, UpdateMethod};

pub const EMPTY: &str = "暂无 profile。请运行 dap sync 或编辑 profiles/local.toml。";
pub const DEMO: &str = include_str!("profiles/demo.toml");
const MAX_BYTES: usize = 65536;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Local,
    Shared,
}

impl Source {
    pub fn namespace(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Local => "local",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shared => "共享",
            Self::Local => "本地",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct ProfileMatch {
    pub source: Source,
    pub id: String,
    pub index: usize,
}

impl ProfileMatch {
    pub fn identifies(&self, p: &Profile) -> bool {
        self.source == p.source && self.index == p.index && self.id == p.id
    }
}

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
    pub source: Source,
    #[serde(skip_deserializing)]
    pub index: usize,
}

impl Profile {
    pub fn fixed_rate(&self) -> Option<&str> {
        (self.rate != "keep").then_some(&self.rate)
    }

    pub fn key(&self) -> ProfileMatch {
        ProfileMatch {
            source: self.source,
            id: self.id.clone(),
            index: self.index,
        }
    }

    pub fn qualified_id(&self) -> String {
        format!("{}/{}", self.source.namespace(), self.id)
    }

    pub fn target(&self) -> config::Target<'_> {
        config::Target {
            mode: "master",
            address: &self.address,
            rate: self.fixed_rate(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    profiles: Vec<toml::Table>,
}

pub(crate) fn parse(raw: &[u8], source: Source) -> Result<Vec<Profile>> {
    ensure!(raw.len() <= MAX_BYTES, "profile 文件超过 64 KiB。");
    let list: List = toml::from_slice(raw)?;
    ensure!(
        list.profiles.len() <= 100,
        "每个文件最多保存 100 个 profile。"
    );
    let mut all = Vec::with_capacity(list.profiles.len());
    for (i, table) in list.profiles.into_iter().enumerate() {
        let mut p: Profile = table
            .try_into()
            .with_context(|| format!("第 {} 个 profile 格式有误", i + 1))?;
        p.source = source;
        p.index = i + 1;
        p.id.make_ascii_lowercase();
        ensure!(
            (1..=32).contains(&p.id.len())
                && p.id.as_bytes()[0].is_ascii_alphabetic()
                && p.id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            "第 {} 个 profile 的 ID 需用英文字母开头，限 1–32 位字母、数字、短横线和下划线。",
            p.index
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
        all.push(p);
    }
    Ok(all)
}

pub fn choose<'a>(profiles: &'a [Profile], selector: &str) -> Result<&'a Profile> {
    let (source, id) = match selector.split_once('/') {
        Some((ns, id)) if ns.eq_ignore_ascii_case("local") => (Some(Source::Local), id),
        Some((ns, id)) if ns.eq_ignore_ascii_case("shared") => (Some(Source::Shared), id),
        Some(_) => bail!("来源应为 local/ 或 shared/。"),
        None => (None, selector),
    };
    let candidates: Vec<_> = profiles
        .iter()
        .filter(|p| source.is_none_or(|s| p.source == s) && p.id.eq_ignore_ascii_case(id))
        .collect();
    match &candidates[..] {
        [] => bail!("找不到指定的 profile ID，请用 dap list 查看。"),
        [only] => Ok(only),
        _ => {
            let labels = candidates
                .iter()
                .map(|p| {
                    format!(
                        "{} 第 {} 项（{} {} {}）",
                        p.qualified_id(),
                        p.index,
                        p.name,
                        p.address,
                        p.rate
                    )
                })
                .collect::<Vec<_>>()
                .join("、");
            bail!("profile ID 匹配多条记录，已取消。请用 local/ 或 shared/ 限定来源，仍重名时在 TUI 逐行选择。候选项为 {labels}。")
        }
    }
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
    fn preserve_duplicates_and_return_every_match() -> Result<()> {
        let fixed = ENTRY.replace("keep", "500K");
        let mut all = parse(fixed.as_bytes(), Source::Shared)?;
        all.extend(parse(
            format!("{fixed}{ENTRY}{ENTRY}").as_bytes(),
            Source::Local,
        )?);
        assert_eq!(all.len(), 4);
        for (rate, n) in [("2M", 2), ("500K", 4), ("unknown", 2), ("", 2)] {
            assert_eq!(
                all.iter()
                    .filter(|p| p.target().matches("master", "1af12ab4", rate))
                    .count(),
                n
            );
        }
        assert!(all
            .iter()
            .all(|p| !p.target().matches("master", "00000000", "2M")));
        assert_eq!(choose(&all, "shared/Bench")?, &all[0]);
        assert!(choose(&all, "local/bench")
            .unwrap_err()
            .to_string()
            .contains("第 3 项"));
        assert!(choose(&all, "Bench").is_err());
        assert_eq!(choose(&all[..1], "Bench")?, &all[0]);
        assert_ne!(all[2].key(), all[3].key());
        for arg in ["1", "调试台", "1af12ab4", "other/bench", "shared/bench/1"] {
            assert!(choose(&all, arg).is_err());
        }
        Ok(())
    }

    #[test]
    fn invalid_profile_stops_loading_the_whole_list() {
        for bad in [
            ENTRY.replace("keep", "3M"),
            ENTRY.replace("bench", "../test"),
            ENTRY.replace("1AF12AB4", "123"),
            ENTRY.replace("name", "typo"),
            format!("{ENTRY}source = \"shared\""),
            format!("{ENTRY}index = 1"),
            format!("{ENTRY}built_in = true"),
            ENTRY.replace("调试台", "a\\nb"),
            ENTRY.repeat(101),
            "profile = []".into(),
            "profiles = [[1]]".into(),
        ] {
            assert!(parse(bad.as_bytes(), Source::Local).is_err(), "{bad}");
        }
    }
}
