//! The fixture homes with containers several stacks share: `shared` (market, shop, and doze's own daemon for the shared
//! ones, two of them of one image) and `shared-states` (a shop whose shared containers stand in every state there is).
//! Each stack has its own daemon and its own folder under `work`. blog, which uses two of them, is stopped, and asks for
//! `analytics` with other settings than it runs with; wiki, which used one, has no folder any more, and in
//! `shared-nofile` a folder with no doze.hcl in it. In `shared-long` shop has a long name, and in
//! `shared-names` the machine's names are gone, which shop's api was given.
#![allow(
    clippy::disallowed_methods,
    reason = "a fixture's files, made before the window"
)]

use std::path::Path;

use anyhow::Context as _;
use doze_control::fixture::{FixtureDaemon, Script, temp_socket};
use doze_desk::StackKey;

use super::live;

/// The scripts a name plays beside market's: shop's, and doze's own daemon's.
fn beside(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "shared" | "shared-nofile" | "shared-long" | "shared-names" => Some(("shop", "shared")),
        "shared-states" => Some(("shop-states", "shared-states")),
        _ => None,
    }
}

/// Whether `name` is a home whose shared containers nobody runs, because no stack is up: `shared-away`, or
/// `shared-lost`, whose daemon was killed. One of them is not available.
pub(super) fn away(name: &str) -> bool {
    matches!(name, "shared-away" | "shared-lost")
}

/// The record of such a home; no act on it can work.
#[derive(Debug)]
struct Kept(doze_desk::Recorded);

impl doze_desk::Keeper for Kept {
    fn recorded(&self, _: &Path) -> Option<Result<doze_desk::Recorded, String>> {
        Some(Ok(self.0.clone()))
    }

    fn ask(&self, _: &Path, _: bool, _: doze_desk::Asked<'_>) -> Result<(), doze_control::Error> {
        Err(doze_control::Error::Refused(
            "this is a fixture; no daemon starts here".to_owned(),
        ))
    }
}

pub(super) fn keeper(
    name: &str,
    work: &Path,
) -> anyhow::Result<Option<std::sync::Arc<dyn doze_desk::Keeper>>> {
    if !away(name) {
        return Ok(None);
    }
    let crashed = name == "shared-lost";
    let asleep = doze_display::Look::Asleep.word();
    let row = |v: doze_control::InstanceView| doze_control::InstanceView {
        state: if crashed { "unknown" } else { "reaped" }.to_owned(),
        container: if crashed { "unknown" } else { asleep }.to_owned(),
        endpoint: v.endpoint,
        address: v.address,
        domain: v.domain,
        used_by: v.used_by,
        run: v.run,
        unserved: true,
        kind: v.kind,
        engine: v.engine,
        name: v.name,
        ..doze_control::InstanceView::default()
    };
    let script = script("shared", work)?;
    // What the daemon wrote before it went.
    let events: Vec<_> = script
        .steps
        .iter()
        .filter_map(|s| match s {
            doze_control::fixture::Step::Frame(f) => f.event.clone(),
            doze_control::fixture::Step::Wait(_) => None,
        })
        .collect();
    let mut instances: Vec<_> = script.status.instances.into_iter().map(row).collect();
    if let Some(v) = instances.iter_mut().find(|v| v.name == "rabbitmq-4") {
        "failed".clone_into(&mut v.state);
        v.container.clear();
        v.last_error = "the shared container rabbitmq-4 is not available: its port 5672 on 127.0.0.1 is held by beam.smp (pid 812). Its projects' apps look for it there, so doze gives it no other: it comes back once the port is free".to_owned();
    }
    Ok(Some(std::sync::Arc::new(Kept(doze_desk::Recorded {
        instances,
        crashed,
        events: std::sync::Arc::new(events.into()),
    }))))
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
        // `shared` was turned on for `db` since it started: its data does not come along, and a restart asks.
        s.plan = vec![doze_control::ChangeView {
            instance: "db".to_owned(),
            change: "share".to_owned(),
            kind: "container".to_owned(),
            name: "postgres-18".to_owned(),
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
    seed_blog(home, work)?;
    if name == "shared-nofile" {
        std::fs::create_dir_all(work.join("wiki")).context("wiki's folder")?;
    }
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
        let mut s = script(file, work)?;
        if name == "shared-long" && file == "shop" {
            LONG.clone_into(&mut s.status.stack);
        }
        if name == "shared-names" && file == "shop" {
            names_gone(&mut s);
        }
        let meters = live::last_meters(&s);
        let d = FixtureDaemon::start(&temp_socket("app"), s).context("fixture daemon")?;
        live::tick(d.pusher(), meters);
        Ok((key, d))
    })
    .collect()
}

/// What the daemon says of an app that began with names that lead nowhere now.
fn names_gone(s: &mut Script) {
    let given = ["db.shop.doze".to_owned()];
    for v in s.status.instances.iter_mut().filter(|v| v.name == "api") {
        v.checks = vec![doze_control::CheckView {
            id: doze_control::given::NAMES_OFF.to_owned(),
            name: doze_control::given::said(&given, &given).unwrap_or_default(),
            status: "warn".to_owned(),
            ..doze_control::CheckView::default()
        }];
    }
}

/// A stack's name that no head has room for in a narrow window.
pub(crate) const LONG: &str = "northwind-checkout-and-payments-staging";

/// blog: stopped, up yesterday.
pub(super) fn seed_blog(home: &Path, work: &Path) -> anyhow::Result<()> {
    let dir = work.join("blog");
    std::fs::create_dir_all(&dir).context("blog's folder")?;
    std::fs::write(dir.join("doze.hcl"), BLOG).context("blog's doze.hcl")?;
    std::fs::write(dir.join("status.json"), BLOG_STATUS).context("blog's status")?;
    let at = |hours: u64| {
        let t = super::epoch() - std::time::Duration::from_secs(hours * 3600);
        doze_control::Timestamp::from_system_time(t)
            .as_str()
            .to_owned()
    };
    let record = serde_json::json!({
        "schema": 1, "config": dir.join("doze.hcl"), "name": "blog",
        "last_up": at(30), "last_down": at(24), "last_set": ["web", "db", "jobs"],
    });
    let projects = home.join("projects").join("blog");
    std::fs::create_dir_all(&projects).context("blog's record")?;
    std::fs::write(projects.join("project.json"), record.to_string()).context("blog's record")
}

const BLOG: &str = include_str!("../../fixtures/blog/doze.hcl");

const BLOG_STATUS: &str = include_str!("../../fixtures/blog/status.json");

const SHOP: &str = r#"stack = "shop"

container "db" {
  image  = "postgres:18"
  shared = true
}

container "reports-db" {
  image       = "postgres:18"
  shared      = true
  shared_name = "analytics"
}

container "cache" {
  image  = "valkey/valkey:9"
  shared = true
}

container "queue" {
  image  = "rabbitmq:4"
  shared = true
}

container "search" {
  image = "getmeili/meilisearch:v1.11"
}
"#;
