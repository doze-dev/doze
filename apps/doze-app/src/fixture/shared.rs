//! The fixture homes with containers two stacks share: `shared` (market, shop, and doze's own daemon for the shared
//! ones, as DESIGN-2's pictures draw them) and `shared-states` (a shop whose shared containers stand in every state
//! there is). Each stack has its own daemon and its own folder under `work`; blog, which also had a part, has no
//! folder any more.

use std::path::Path;

use anyhow::Context as _;
use doze_control::fixture::{FixtureDaemon, Script, temp_socket};
use doze_desk::StackKey;

use super::live;

/// The scripts a name plays beside market's: shop's, and doze's own daemon's.
fn beside(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "shared" => Some(("shop", "shared")),
        "shared-states" => Some(("shop-states", "shared-states")),
        _ => None,
    }
}

/// Whether `name` is one of these homes.
pub(super) fn is(name: &str) -> bool {
    beside(name).is_some()
}

/// A script of `doze-control/testdata/shared`, its folders put under `work`.
pub(super) fn script(file: &str, work: &Path) -> anyhow::Result<Script> {
    let at = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/doze-control/testdata/shared")
        .join(format!("{file}.ndjson"));
    let mut s = Script::load(&at).with_context(|| format!("fixture shared/{file}"))?;
    s.verb_delay = std::time::Duration::from_millis(700);
    s.hold = true;
    let here = |dir: &str| {
        dir.strip_prefix("~/Code/").map_or_else(
            || dir.to_owned(),
            |rest| work.join(rest).display().to_string(),
        )
    };
    s.status.dir = here(&s.status.dir);
    for u in s
        .status
        .instances
        .iter_mut()
        .flat_map(|i| i.used_by.iter_mut())
    {
        u.dir = here(&u.dir);
    }
    if file == "shop" {
        // `shared` was turned on for `db` since it started: a restart starts it empty, and asks.
        s.plan = vec![doze_control::ChangeView {
            instance: "db".to_owned(),
            change: "share".to_owned(),
            kind: "container".to_owned(),
            name: "postgres:18".to_owned(),
            ..Default::default()
        }];
    }
    s.build = Some(doze_cli::ctx::build());
    Ok(s)
}

/// Starts the daemons beside market's, their folders and their sockets' places in `home`.
pub(super) fn start(
    name: &str,
    (home, work): (&Path, &Path),
) -> anyhow::Result<Vec<(StackKey, FixtureDaemon)>> {
    let Some((shop, owner)) = beside(name) else {
        return Ok(Vec::new());
    };
    let dir = work.join("shop");
    std::fs::create_dir_all(&dir).context("shop's folder")?;
    std::fs::write(dir.join("doze.hcl"), SHOP).context("shop's doze.hcl")?;
    let old = super::epoch() - std::time::Duration::from_secs(24 * 3600);
    std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join("doze.hcl"))?
        .set_modified(old)?;
    [
        (
            StackKey::new(home.join("projects").join("shop-shared-fixture")),
            shop,
        ),
        (doze_projects::shared::key(home), owner),
    ]
    .into_iter()
    .map(|(key, file)| {
        std::fs::create_dir_all(key.run_dir()).context("fixture home")?;
        std::fs::write(key.socket(), "").context("fixture socket marker")?;
        let s = script(file, work)?;
        let meters = live::last_meters(&s);
        let d = FixtureDaemon::start(&temp_socket("app"), s).context("fixture daemon")?;
        live::tick(d.pusher(), meters);
        Ok((key, d))
    })
    .collect()
}

const SHOP: &str = r#"stack = "shop"

container "db" {
  image  = "postgres:18"
  shared = true
}

container "cache" {
  image  = "valkey/valkey:9"
  shared = true
}

container "search" {
  image = "getmeili/meilisearch:v1.11"
}
"#;
