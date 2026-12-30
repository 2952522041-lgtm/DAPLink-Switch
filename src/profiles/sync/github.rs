use super::Subscription;
use anyhow::{bail, ensure, Context, Result};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::{
    fmt,
    time::{Duration, SystemTime},
};

// Only transport failures and temporary HTTP errors offer the paste fallback.
#[derive(Debug)]
pub struct Unavailable {
    pub subscription: Subscription,
    pub reason: String,
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "无法获取 {}。{}", self.subscription, self.reason)
    }
}

impl std::error::Error for Unavailable {}

fn unavailable(source: &Subscription, reason: impl Into<String>) -> anyhow::Error {
    Unavailable {
        subscription: source.clone(),
        reason: reason.into(),
    }
    .into()
}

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
    let response = agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| unavailable(source, format!("无法连接 GitHub，请检查网络（{e}）。")))?;
    read_response(source, response)
}

fn read_response(
    source: &Subscription,
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<Vec<u8>> {
    match response.status().as_u16() {
        200 => response
            .body_mut()
            .with_config()
            .limit(super::MAX_INPUT as u64)
            .read_to_vec()
            .map_err(|err| match err {
                ureq::Error::BodyExceedsLimit(_) => anyhow::anyhow!("GitHub 响应超过 1 MiB。"),
                _ => unavailable(source, format!("读取 GitHub 响应失败（{err}）。")),
            }),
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
                    return Err(unavailable(
                        source,
                        format!(
                            "GitHub 匿名请求已限流，请约 {} 分钟后重试。",
                            wait.as_secs() / 60 + 1
                        ),
                    ));
                }
            }
            Err(unavailable(
                source,
                "GitHub 拒绝访问或匿名请求已限流，请稍后重试。",
            ))
        }
        status @ (408 | 500..=599) => Err(unavailable(
            source,
            format!("GitHub 请求失败（HTTP {status}），请稍后重试。"),
        )),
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
    toml_block(body)?.context("Issue 正文缺少 TOML 代码块。")
}

pub(super) fn toml_block(body: &str) -> Result<Option<String>> {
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
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_temporary_http_errors_offer_a_browser_fallback() -> Result<()> {
        let source = Subscription::default();
        for status in [403, 408, 429, 500, 503, 301, 400, 404, 410] {
            let response = ureq::http::Response::builder()
                .status(status)
                .body(ureq::Body::builder().data(""))?;
            let err = read_response(&source, response).unwrap_err();
            assert_eq!(
                err.is::<Unavailable>(),
                matches!(status, 403 | 408 | 429 | 500 | 503),
                "{status}"
            );
        }
        Ok(())
    }
}
