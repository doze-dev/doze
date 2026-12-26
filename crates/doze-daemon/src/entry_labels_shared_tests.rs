//! A shared container is shown as one of the stack's own with the same block is: everything but who listens for it.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::view::declared;
use doze_control::InstanceView;

const ADDRESS: &str = "container.db.address";

/// The view of `container "db"` with `body`, of this stack's own and shared, both reached at `address`.
fn both(names: bool, body: &str, address: &str) -> [InstanceView; 2] {
    let host = doze_config::split_host_port(address).unwrap().0;
    let web = BTreeMap::from([("web".to_owned(), format!("{host}:15672"))]);
    let ports = if body.contains("port \"web\"") {
        web
    } else {
        BTreeMap::new()
    };
    let dir = std::env::temp_dir().join(format!("dzd-labels-{}", std::process::id()));
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let cat = crate::entry::catalog(Path::new(&path)).unwrap();
    [false, true].map(|shared| {
        let src = format!(
            "defaults {{\n  names = {names}\n}}\ncontainer \"db\" {{\n{body}\n{}}}\napp \"api\" {{\n  run = \"true\"\n  env = {{ DB = {ADDRESS} }}\n}}\n",
            if shared { "  shared = true\n" } else { "" }
        );
        let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env.clone(), |o| {
            doze_config::parse(&src, &path, o, true)
        })
        .unwrap();
        let i = cfg.instance("db").unwrap();
        let mut l = if shared {
            shared_label(i, &cat, address, &ports)
        } else {
            own_label(i, &cat, address)
        };
        crate::own_url::from_inside(&mut l, i, &cfg.stack());
        let registry = doze_names::Peek::default();
        declared("db", Some(&l), names.then_some(&registry))
    })
}

/// As `assemble` makes the labels of a container that it bound at `address`.
fn own_label(i: &Instance, cat: &Catalog, address: &str) -> Labels {
    let f = fronted_one(i, cat, false, Path::new("/run")).unwrap();
    let addressing = match address.starts_with("127.") {
        true => doze_bind::Addressing::Off,
        false => doze_bind::Addressing::Shared,
    };
    let home = std::env::temp_dir().join("no-such-doze-home");
    let zone = crate::names::Zone::given(&home, "shared", addressing);
    let plan = zone.plan(std::slice::from_ref(&f)).unwrap();
    let grant = zone.grant(&plan, &f, Path::new("/run"));
    let mut l = label(i, cat, Some(&grant));
    l.endpoint = address.to_owned();
    l
}

#[tokio::test]
async fn it_is_shown_as_a_container_of_the_stacks_own() {
    let postgres = "  image = \"postgres:18\"\n  port = 5432\n  env = { POSTGRES_PASSWORD = \"pw\" }\n  url = \"postgres://postgres:pw@$HOST:$PORT/shop\"";
    let page = "  image = \"nginx:1\"\n  port = 8088";
    let queue = "  image = \"rabbitmq:4-management\"\n  port = 5672\n  url = \"amqp://$HOST:$PORT\"\n  port \"web\" { port = 15672 }";
    for (names, body, address) in [
        (true, queue, "db.shared.doze:5672"),
        (false, queue, "127.0.0.1:5672"),
        (true, postgres, "db.shared.doze:5432"),
        (false, postgres, "127.0.0.1:5432"),
        (true, page, "db.shared.doze:8088"),
        (false, page, "127.0.0.1:8088"),
    ] {
        let [own, mut shared] = both(names, body, address);
        assert_eq!(shared.address, address);
        assert!(names || shared.localhost == address);
        shared.localhost.clone_from(&own.localhost);
        for p in &mut shared.ports {
            assert!(names || p.localhost == p.address);
            p.localhost.clear();
        }
        // Which container its client is found in is its own.
        let theirs = shared.connect.as_mut().and_then(|c| c.inside.as_mut());
        let ours = own.connect.as_ref().and_then(|c| c.inside.as_ref());
        if let (Some(theirs), Some(ours)) = (theirs, ours) {
            assert_eq!(theirs.container, "shared.postgres-18");
            assert!(ours.container.ends_with("-db"), "{}", ours.container);
            theirs.container.clone_from(&ours.container);
        }
        assert_eq!(shared, own, "{names} {body}");
    }
    let [_, db] = both(true, postgres, "db.shared.doze:5432");
    assert_eq!(db.url, "postgres://postgres:pw@db.shared.doze:5432/shop");
    assert_eq!(db.env["DB_URL"], db.url);
    assert_eq!(db.connect.unwrap().program, "psql");
}

/// The client in the container dials the port the container listens on, not the one people reach it at, with the same
/// sign-in; its password is in a variable there too.
#[tokio::test]
async fn a_client_in_the_container_dials_the_containers_own_port() {
    let moved = "  image = \"postgres:18\"\n  port = 5432\n  host_port = 6000\n  url = \"postgres://shop:s3cret@$HOST:$PORT/shop\"";
    for v in both(true, moved, "db.shop.doze:6000") {
        let c = v.connect.unwrap();
        assert_eq!(c.args[..4], ["-h", "db.shop.doze", "-p", "6000"]);
        let inside = c.inside.unwrap();
        let args = ["-h", "127.0.0.1", "-p", "5432", "-U", "shop", "-d", "shop"];
        assert_eq!(inside.args, args);
        assert_eq!(inside.env["PGPASSWORD"], "s3cret");
        assert_eq!(inside.env, c.env);
    }
}
