use super::*;
use crate::profiles::DEMO;
use serde_json::json;

fn issue(block: &str) -> Vec<u8> {
    let body = format!("# DAPLink 共享配置\r\n\r\n```sh\r\ndap sync\r\n```\r\n\r\n```toml\r\n{block}\r\n```\r\n\r\n## 维护说明");
    json!({"body":body,"comments":[{"body":"```toml\ninvalid\n```"}]})
        .to_string()
        .into_bytes()
}

fn publish(store: &Store, block: &str) -> Result<Report> {
    run_with(store, Mode::Apply, |_| Ok(issue(block)))
}

#[test]
fn manual_and_github_updates_share_one_backup_with_original_metadata() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::new(tmp.path());
    store.init()?;
    fs::write(&store.local, DEMO)?;
    let source = store.subscription(false)?;
    let stamp = "2025-11-15T00:00:00Z";
    let original = format!("# dap-sync {source} {stamp}\n{DEMO}");
    fs::write(&store.shared, &original)?;
    assert_eq!(store.load()?.update_method, Some(UpdateMethod::Github));

    let edited = DEMO.replace("375f0497", "00000002");
    let block = format!("```toml\n{edited}```");
    let report = import(&store, source.clone(), &block, false)?;
    assert!(report.changed);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.update_method, UpdateMethod::Manual);
    assert_eq!(store.load()?.update_method, Some(UpdateMethod::Manual));
    assert_eq!(fs::read_to_string(&store.backup)?, original);

    // Updating only the method and timestamp does not consume the old backup.
    assert!(!publish(&store, &edited)?.changed);
    assert_eq!(store.load()?.update_method, Some(UpdateMethod::Github));
    assert_eq!(rollback(&store)?.update_method, UpdateMethod::Github);
    assert_eq!(fs::read_to_string(&store.shared)?, original);
    assert_eq!(store.load()?.synced_at.as_deref(), Some(stamp));

    import(&store, source, &edited, false)?;
    let manual = fs::read(&store.shared)?;
    assert!(publish(&store, DEMO)?.changed);
    assert_eq!(rollback(&store)?.update_method, UpdateMethod::Manual);
    assert_eq!(fs::read(&store.shared)?, manual);
    assert_eq!(fs::read_to_string(&store.local)?, DEMO);
    Ok(())
}

#[test]
fn bad_or_stale_imports_preserve_cache_and_backup() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::new(tmp.path());
    let source = store.subscription(false)?;
    publish(&store, DEMO)?;
    publish(&store, &DEMO.replace("2M", "1M"))?;
    let cache = fs::read(&store.shared)?;
    let backup = fs::read(&store.backup)?;
    let block = format!("```toml\n{DEMO}```");
    for input in [
        String::new(),
        "profiles=[]".into(),
        "```toml\n```".into(),
        format!("```toml\n{DEMO}"),
        format!("{block}\n\n{block}"),
        format!("```sh\n{DEMO}```"),
        format!("{DEMO}\n[[profiles]]\nid='incomplete'"),
        DEMO.replace("2M", "bad"),
        DEMO.repeat(34),
        format!("{DEMO}#{}", "x".repeat(65536)),
        format!("{block}\n{}", "x".repeat(MAX_INPUT)),
    ] {
        assert!(import(&store, source.clone(), &input, false).is_err());
        assert_eq!(fs::read(&store.shared)?, cache);
        assert_eq!(fs::read(&store.backup)?, backup);
    }
    fs::write(&store.config, "[sync]\nrepo='team/other'\nissue=42")?;
    assert!(import(&store, source, DEMO, false).is_err());
    assert_eq!(fs::read(&store.shared)?, cache);
    assert_eq!(fs::read(&store.backup)?, backup);
    let report = import(&store, store.subscription(false)?, DEMO, false)?;
    assert_eq!(report.source, "team/other#42");
    assert!(!store.backup.exists());
    Ok(())
}

#[test]
fn anonymous_issue_preview_is_read_only_and_rollback_is_offline() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::new(tmp.path());
    let preview = run_with(&store, Mode::Preview, |source| {
        assert_eq!(source.to_string(), "trident-rm/DAPLink-Switch#1");
        Ok(issue(DEMO))
    })?;
    assert!(!preview.changed);
    assert_eq!(preview.changes.len(), 3);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 0);
    assert!(publish(&store, DEMO)?.changed);
    let original = fs::read(&store.shared)?;
    assert!(!store.backup.exists() && !store.local.exists());
    let catalog = store.load()?;
    assert_eq!(catalog.profiles.len(), 3);
    assert!(catalog.synced_at.is_some());
    assert_eq!(
        catalog.origin.as_deref(),
        Some("trident-rm/DAPLink-Switch#1")
    );

    let modified = DEMO.replace("375f0497", "01234567");
    let preview = run_with(&store, Mode::Preview, |_| Ok(issue(&modified)))?;
    assert_eq!(preview.changes.len(), 1);
    assert!(preview.changes[0].contains("375f0497") && preview.changes[0].contains("01234567"));
    assert_eq!(fs::read(&store.shared)?, original);
    assert!(!store.backup.exists());
    let result = publish(&store, &modified)?;
    assert_eq!(preview.changes, result.changes);
    assert!(!publish(&store, &modified)?.changed);
    assert_eq!(fs::read(&store.backup)?, original);
    let offline = |_: &Subscription| panic!("rollback attempted a download");
    assert!(run_with(&store, Mode::Rollback, offline)?.changed);
    assert_eq!(fs::read(&store.shared)?, original);
    assert!(run_with(&store, Mode::Rollback, offline).is_err());
    Ok(())
}

#[test]
fn duplicates_and_order_survive_removal_and_rollback() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::new(tmp.path());
    store.init()?;
    fs::write(&store.local, DEMO)?;
    let first = DEMO.split("[[profiles]]").nth(1).unwrap();
    let dup = format!("{DEMO}\n[[profiles]]{first}");
    publish(&store, &dup)?;
    assert_eq!(store.load()?.profiles.len(), 7);
    let changes = publish(&store, DEMO)?.changes;
    assert_eq!(changes.len(), 1);
    assert!(changes[0].starts_with("- trident"));
    rollback(&store)?;
    let entries = store.load()?.profiles;
    assert_eq!(entries[3].id, entries[0].id);
    assert_eq!(entries[3].index, 4);
    assert_eq!(entries[4].source, Source::Local);
    assert_eq!(fs::read_to_string(&store.local)?, DEMO);
    let mut reversed = entries[..4].to_vec();
    reversed.reverse();
    assert_eq!(diff(&entries[..4], &reversed), ["共享清单顺序已变化"]);
    Ok(())
}

#[test]
fn invalid_responses_and_failed_backup_never_replace_the_active_snapshot() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::new(tmp.path());
    publish(&store, DEMO)?;
    let old = fs::read(&store.shared)?;
    let good = format!("```toml\n{DEMO}\n```");
    for response in [
        b"not json".to_vec(),
        issue(""),
        issue("profiles=[]"),
        issue("bad toml"),
        issue(&DEMO.replace("2M", "bad")),
        issue(&DEMO.replace("2M", "keep").replace("trident", "../x")),
        issue(&format!("#{}\n{DEMO}", "a".repeat(65536))),
        json!({"body":null}).to_string().into_bytes(),
        json!({"body":"```sh\ndap sync\n```"})
            .to_string()
            .into_bytes(),
        json!({"body":good,"pull_request":{}})
            .to_string()
            .into_bytes(),
        json!({"body":format!("{good}\n{good}")})
            .to_string()
            .into_bytes(),
        json!({"body":format!("```toml\n{DEMO}")})
            .to_string()
            .into_bytes(),
        json!({"body":format!("```toml\n{DEMO}\n# missing closing fence ```")})
            .to_string()
            .into_bytes(),
        json!({"body":format!("````markdown\n{good}\n````")})
            .to_string()
            .into_bytes(),
    ] {
        assert!(run_with(&store, Mode::Apply, |_| Ok(response)).is_err());
        assert_eq!(fs::read(&store.shared)?, old);
        assert!(!store.backup.exists());
    }
    assert!(run_with(&store, Mode::Apply, |_| anyhow::bail!("offline")).is_err());
    fs::write(store.backup.parent().unwrap(), "not a directory")?;
    assert!(publish(&store, &DEMO.replace("2M", "1M")).is_err());
    assert_eq!(fs::read(&store.shared)?, old);
    Ok(())
}

#[test]
fn changed_subscription_takes_effect_only_on_success_even_if_contents_identical() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::new(tmp.path());
    publish(&store, DEMO)?;
    let next = DEMO.replace("2M", "1M");
    publish(&store, &next)?;
    let old = fs::read(&store.shared)?;
    let old_backup = fs::read(&store.backup)?;
    let pending = fetch_issue(&store, |_| Ok(issue(DEMO)))?;
    fs::write(&store.config, "[sync]\nrepo='org/project'\nissue=123\n")?;
    assert!(apply(&store, pending, false).is_err());
    assert!(run_with(&store, Mode::Apply, |_| anyhow::bail!("network failure")).is_err());
    assert_eq!(fs::read(&store.shared)?, old);
    assert_eq!(fs::read(&store.backup)?, old_backup);
    let catalog = store.load()?;
    assert_eq!(catalog.subscription.to_string(), "org/project#123");
    assert_eq!(
        catalog.origin.as_deref(),
        Some("trident-rm/DAPLink-Switch#1")
    );
    assert!(publish(&store, &next)?.changed);
    assert!(!store.backup.exists());
    assert_eq!(store.load()?.origin.as_deref(), Some("org/project#123"));
    fs::write(&store.backup, old_backup)?;
    assert!(rollback(&store).is_err());
    for invalid in [
        "repo='../outside'",
        "repo='org/name?test'",
        "repo='a/b/c'",
        "issue=0",
    ] {
        fs::write(&store.config, format!("[sync]\n{invalid}"))?;
        assert!(run_with(&store, Mode::Apply, |_| panic!(
            "invalid config reached network"
        ))
        .is_err());
    }
    Ok(())
}
