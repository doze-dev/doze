//! The stopped stacks a fixture home holds: acme, and for a shot of a long list more of its kind.

use std::path::Path;

use anyhow::Context as _;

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
