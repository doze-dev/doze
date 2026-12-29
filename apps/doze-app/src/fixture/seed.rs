//! The stopped stacks a fixture home holds (acme, and for a shot of a long list more of its kind), and the running
//! stacks' own doze.hcl where their scripts say they run from.
#![allow(
    clippy::disallowed_methods,
    reason = "a fixture's files, made before the window"
)]

use std::path::Path;

use anyhow::Context as _;

use doze_control::fixture::Script;

use super::{epoch, own};

/// More stopped stacks beside acme, for a shot of a long list (`DOZE_FIXTURE_STOPPED=N`, prototype D): each a copy of
/// acme under its own name.
const MORE: [&str; 10] = [
    "billing", "chat", "docs", "inbox", "ledger", "maps", "notes", "payroll", "tickets", "wiki",
];

pub(super) fn seed_stopped(home: &Path, work: &Path) -> anyhow::Result<()> {
    let n = std::env::var("DOZE_FIXTURE_STOPPED")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    seed_one(home, work, "acme")?;
    for name in MORE.iter().take(n) {
        seed_one(home, work, name)?;
    }
    Ok(())
}

fn seed_one(home: &Path, work: &Path, name: &str) -> anyhow::Result<()> {
    let dir = work.join(name);
    std::fs::create_dir_all(&dir).context("acme")?;
    for f in ["doze.hcl", "status.json"] {
        std::fs::copy(own().join("acme").join(f), dir.join(f)).context("acme files")?;
    }
    let then = epoch() - std::time::Duration::from_secs(3 * 24 * 3600);
    let at = |t| {
        doze_control::Timestamp::from_system_time(t)
            .as_str()
            .to_owned()
    };
    let record = serde_json::json!({
        "schema": 1,
        "config": dir.join("doze.hcl"),
        "name": name,
        "last_up": at(then),
        "last_down": at(then + std::time::Duration::from_secs(6 * 3600)),
        "last_set": ["api", "web", "db"],
    });
    let projects = home.join("projects").join(name);
    std::fs::create_dir_all(&projects).context("acme record")?;
    std::fs::write(projects.join("project.json"), record.to_string()).context("acme record")?;
    Ok(())
}

/// The stack's doze.hcl where its script says it runs from: market's (the Grid quotes it), shop's (from
/// doze-examples); each shown on the Setup tab.
pub(super) fn seed_config(name: &str, work: &Path, s: &mut Script) -> anyhow::Result<()> {
    let loaded = s.status.loaded.to_system_time();
    if name.starts_with("market") {
        s.status.dir = seed_market(work, loaded)?;
    } else if name.starts_with("shop") {
        let src = own().join("shop").join("doze.hcl");
        s.status.dir = seed_file(work, "shop", &src, loaded)?;
    }
    Ok(())
}

/// market's doze.hcl in `work`; its folder.
fn seed_market(work: &Path, loaded: Option<std::time::SystemTime>) -> anyhow::Result<String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/doze-desk/testdata/go/hcl/market.hcl");
    let dir = seed_file(work, "market", &src, loaded)?;
    // `$DOZE_APP_FIXTURE_BROKEN`: its doze.hcl does not load: orders' port is a word (line 204), and the CLI says so.
    if std::env::var_os("DOZE_APP_FIXTURE_BROKEN").is_some() {
        let file = Path::new(&dir).join("doze.hcl");
        let text = std::fs::read_to_string(&file).context("market's doze.hcl")?;
        let broken = text.replacen("  port  = 8003\n", "  port  = \"eighty\"\n", 1);
        std::fs::write(&file, broken).context("market's doze.hcl")?;
        if let Some(t) = loaded.and_then(|l| l.checked_sub(std::time::Duration::from_secs(60))) {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&file)?
                .set_modified(t)?;
        }
        let said = r#"{"ok":false,"error":{"code":"config_invalid","message":"the stack's config has a mistake —\n\nError: Unsuitable value type\n\n  on doze.hcl line 204, in app \"orders\":\n 204:   port  = \"eighty\"\n\nUnsuitable value: a number is required"}}"#;
        std::fs::write(Path::new(&dir).join("status.json"), said).context("market's status")?;
    }
    Ok(dir)
}

/// The file `src` as `work/<name>/doze.hcl`, saved a minute before the stack read it, as Go's fixture does (not
/// "doze.hcl changed"); its folder.
fn seed_file(
    work: &Path,
    name: &str,
    src: &Path,
    loaded: Option<std::time::SystemTime>,
) -> anyhow::Result<String> {
    let dir = work.join(name);
    std::fs::create_dir_all(&dir).with_context(|| name.to_owned())?;
    std::fs::copy(src, dir.join("doze.hcl")).with_context(|| format!("{name}'s doze.hcl"))?;
    if let Some(t) = loaded.and_then(|l| l.checked_sub(std::time::Duration::from_secs(60))) {
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.join("doze.hcl"))?;
        f.set_modified(t)?;
    }
    Ok(dir.display().to_string())
}
