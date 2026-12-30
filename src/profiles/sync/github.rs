use super::Subscription;
use anyhow::{bail, ensure, Context, Result};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::time::{Duration, SystemTime};

pub(super) fn get(source: &Subscription) -> Result<Vec<u8>> {
    let url = format!(
        "https://api.github.com/repos/{}/issues/{}",
        source.repo, source.issue
    );
    let agent = ureq::Agent::config_builder()
        .user_agent(concat!("daplink-switch/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut response = agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("无法连接 GitHub，请检查网络。")?;
    match response.status().as_u16() {
        200 => Ok(response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()?),
        403 | 429 => {
            let headers = response.headers();
            let reset = headers
                .get("x-ratelimit-reset")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .and_then(|seconds| {
                    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
                })
                .and_then(|time| time.duration_since(SystemTime::now()).ok());
            if headers
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v == "0")
            {
                if let Some(wait) = reset {
                    bail!(
                        "GitHub 匿名请求已限流，请约 {} 分钟后重试。",
                        wait.as_secs() / 60 + 1
                    );
                }
            }
            bail!("GitHub 拒绝访问或匿名请求已限流，请稍后重试。");
        }
        404 | 410 => bail!("未找到公开 Issue，请检查 dap config 中的订阅源。"),
        status => bail!("GitHub 请求失败（HTTP {status}），请核对订阅源。"),
    }
}

pub(super) fn payload(response: &[u8]) -> Result<String> {
    let json: serde_json::Value =
        serde_json::from_slice(response).context("GitHub 响应格式有误。")?;
    ensure!(
        json.get("pull_request").is_none(),
        "该编号是 PR，请指定 Issue。"
    );
    let body = json["body"].as_str().context("Issue 缺少正文。")?;
    let mut found = None;
    let mut events = Parser::new(body).into_offset_iter();
    while let Some((event, span)) = events.next() {
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) = event else {
            continue;
        };
        if !info.trim().eq_ignore_ascii_case("toml") {
            continue;
        }
        ensure!(found.is_none(), "Issue 正文只能有一个 TOML 代码块。");
        // CommonMark closes a missing fence at end of input. Do not publish
        // a partially edited list, even if its current contents parse as TOML.
        let block = body[span].trim_end();
        let fence = block.chars().next().context("代码块为空。")?;
        let opening = block.chars().take_while(|&c| c == fence).count();
        let closing = block.lines().next_back().unwrap_or_default().trim();
        ensure!(
            opening >= 3 && closing.len() >= opening && closing.chars().all(|c| c == fence),
            "Issue 中的 TOML 代码块未闭合。"
        );
        let mut text = String::new();
        for (event, _) in events.by_ref() {
            match event {
                Event::Text(chunk) => text.push_str(&chunk),
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        found = Some(text);
    }
    found.context("Issue 正文缺少 TOML 代码块。")
}
