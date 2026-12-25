//! A project's own name for a shared container, from its doze.hcl to the address its apps are given, with the registry of a
//! folder of the test's own.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::fake::{Shared, daemon_of, settings};
use super::super::stand_in::StandIn;
use super::super::using::{AsTold, Joins, Uses};
use crate::share::Limits;
use doze_bind::Addressing;
use doze_config::Config;
use doze_control::{Op, ShareAsk};
use doze_engine::outside::Outside;
use doze_names::{Name, Registry};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const COMMON: &str = "postgres-18.shared.doze";
const DB: &str =
    "container \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n  shared = true\n}\n";

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Home {
    /// A socket's path has to fit in 103 bytes.
    fn new(n: u8) -> Home {
        let dir = std::env::temp_dir().join(format!("o{n}{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }

    fn names(&self) -> Registry {
        Registry::open(&self.0, "doze")
    }

    /// The daemon that runs the containers, which says `address`, and has the name in it.
    fn hidden(&self, address: &str, second: bool) -> StandIn {
        let run = crate::ctl::RunDir::of(doze_projects::shared::key(&self.0).dir());
        let hidden = StandIn::at(&run.socket());
        {
            let mut s = hidden.now();
            (s.address, s.second) = (address.into(), second);
        }
        self.names().claim(&name(COMMON)).unwrap();
        hidden
    }

    /// `src` in the stack shop, read as its daemon reads it.
    fn read(&self, src: &str, names: bool) -> (Config, Uses) {
        let text = format!(
            "stack = \"shop\"\ndefaults {{\n  names = {names}\n}}\n{src}{}",
            api(src)
        );
        let path = self.0.join("doze.hcl");
        std::fs::write(&path, text).unwrap();
        tokio::task::block_in_place(|| {
            let joins = Joins::new(&env(&self.0), self.0.join("no-such-doze"), "dev").unwrap();
            let cfg = load(&path, &self.0, &joins);
            for i in cfg.instances.iter().filter(|i| i.shared().is_some()) {
                joins.share(i).unwrap();
            }
            (cfg, joins.uses())
        })
    }
}

fn env(home: &Path) -> BTreeMap<String, String> {
    // The machine leads names here.
    BTreeMap::from([
        ("DOZE_HOME".into(), home.to_string_lossy().into_owned()),
        ("DOZE_ZONE".into(), "on".into()),
    ])
}

fn load(path: &Path, home: &Path, shares: &dyn doze_config::Shares) -> Config {
    let path = path.to_string_lossy();
    crate::entry::load(&path, "0.0.0", &doze_config::NoModules, env(home), shares).unwrap()
}

fn name(host: &str) -> Name {
    Name {
        host: host.into(),
        tier: doze_names::Tier::Qualified,
    }
}

/// An app that is given the address of `db`.
fn api(src: &str) -> String {
    match src.contains("\"db\"") {
        true => {
            "app \"api\" {\n  run = \"true\"\n  env = { AT = container.db.address }\n}\n".into()
        }
        false => String::new(),
    }
}

fn given(cfg: &Config) -> String {
    let api = cfg.instance("api").unwrap();
    api.command().unwrap().env["AT"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_apps_have_the_stacks_own_name_where_there_is_one() {
    let common = "postgres-18.shared.doze:5433";
    let port = "127.0.0.1:41000";
    for (n, (names, told, second, want)) in [
        (true, common, true, "db.shop.doze:5433"),
        // The daemon that runs it is of an older doze.
        (true, common, false, common),
        // Names lead nowhere here, or this project has them off.
        (true, port, false, port),
        (true, port, true, port),
        (false, port, false, port),
    ]
    .into_iter()
    .enumerate()
    {
        let home = Home::new(u8::try_from(n).unwrap());
        let _hidden = home.hidden(told, second);
        let (cfg, uses) = home.read(DB, names);
        assert_eq!(given(&cfg), want);
        let own = want.starts_with("db.");
        let (db, reg) = (&uses["db"], home.names());
        assert_eq!(reg.resolve("db.shop.doze").is_some(), own);
        assert!(!own || reg.resolve("db.shop.doze") == reg.resolve(COMMON));
        // What the project says of it: its own name, and beside it what it was told.
        let view = db.view(None, None);
        assert_eq!(view.shared, "postgres-18");
        assert_eq!(view.shared_address, if own { told } else { "" });
        // It is compared with what it was told, not with what it calls it.
        assert!(db.still().await.unwrap());
        assert_eq!(db.ready().await.unwrap().endpoint.backend, want);
        // The file read again while it runs says the same, and asks nobody.
        let again = AsTold::of(&uses);
        assert_eq!(
            given(&load(&home.0.join("doze.hcl"), &home.0, &again)),
            want
        );
    }
}

/// It is there for this project as soon as there is a container.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_starts_without_it_has_its_name_too() {
    let home = Home::new(10);
    let hidden = home.hidden("postgres-18.shared.doze:5432", true);
    hidden.now().differs = true;
    let (cfg, uses) = home.read(DB, true);
    assert_eq!(given(&cfg), "db.shop.doze:5432");
    let view = uses["db"].view(None, None);
    assert!(view.last_error.contains("other settings"), "{view:?}");
    assert_eq!(view.shared_address, "");
    // The other project's settings are the same by now.
    hidden.now().differs = false;
    let ready = uses["db"].ready().await.unwrap();
    assert_eq!(ready.endpoint.backend, "db.shop.doze:5432");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_another_program_has_is_left_to_it_and_said() {
    let home = Home::new(11);
    let _hidden = home.hidden("postgres-18.shared.doze:5432", true);
    // Another registry of this process is another program's when it has the name for something else.
    let theirs = Registry::open(&home.0, "nginx")
        .claim(&name("db.shop.doze"))
        .unwrap();
    let (cfg, uses) = home.read(DB, true);
    assert_eq!(given(&cfg), "postgres-18.shared.doze:5432");
    assert_eq!(home.names().resolve("db.shop.doze"), Some(theirs.ip));
    let held = uses["db"].name_held();
    assert!(
        held.starts_with("db.shop.doze is held by nginx (pid "),
        "{held}"
    );
    // It is in the view, as for a container of the stack's own.
    let cat = crate::entry::catalog(&home.0.join("doze.hcl")).unwrap();
    let l = crate::entry::label_of(&uses["db"], cfg.instance("db").unwrap(), &cat);
    assert_eq!(uses["db"].view(Some(&l), None).name_held, held);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_blocks_of_one_container_have_a_name_each() {
    let home = Home::new(12);
    let _hidden = home.hidden("postgres-18.shared.doze:5432", true);
    let src = format!("{DB}{}", DB.replace("\"db\"", "\"reports\""));
    let (cfg, uses) = home.read(&src, true);
    let at = |b: &str| uses[b].address().to_owned();
    assert_eq!(
        [at("db"), at("reports")],
        ["db.shop.doze:5432", "reports.shop.doze:5432"]
    );
    let reg = home.names();
    for host in ["db.shop.doze", "reports.shop.doze"] {
        assert_eq!(reg.resolve(host), reg.resolve(COMMON), "{host}");
    }
    assert_eq!(given(&cfg), "db.shop.doze:5432");
}

/// `name` of the shared containers, as `shop` with names on asks for it: ready.
async fn ready(s: &Shared, name: &str, image: &str) {
    let ask = ShareAsk {
        no_names: false,
        settings: settings(image, s.port),
        ..s.ask(name, "shop")
    };
    let r = s.call(Op::ShareReady, ask).await;
    assert!(r.ok && r.share.unwrap().second, "{}", r.error);
}

/// The daemon that runs the containers itself: a web server has its route by either name, also with the next daemon, and
/// asking for a name wakes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_follows_the_daemon_that_runs_the_container() {
    let dir = super::super::fake::folder("own-name");
    let seen = Arc::default();
    let with = |dir: PathBuf| daemon_of_own(dir, &seen);
    let s = with(dir.clone()).await;
    ready(&s, "web", "nginx:1").await;
    let reg =
        Registry::open(&dir.join("home"), "doze").with_net(doze_names::pool::TRANSLATED_LOOPBACK);
    reg.also(&name("web.shop.doze"), "web.shared.doze").unwrap();
    let (first, second) = ("web.shared.doze", "web.shop.doze");
    let at = reg.resolve(first).unwrap();
    let same = |routed: bool| {
        assert_eq!(reg.resolve(second), Some(at));
        assert_eq!(reg.front_target(first).is_some(), routed);
        assert_eq!(reg.front_target(second), reg.front_target(first));
    };
    same(true);
    assert!(s.act(Op::Sleep, "web").await.ok);
    same(true);
    assert!(!s.running("web"), "asking for its name woke it");
    let dir = s.stopped().await;
    same(false);
    let s = with(dir).await;
    same(true);
    s.end().await;
}

async fn daemon_of_own(dir: PathBuf, seen: &Arc<super::super::fake::Seen>) -> Shared {
    daemon_of(&dir, Addressing::Own, Limits::default(), seen.clone()).await
}
