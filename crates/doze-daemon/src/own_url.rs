//! A container's or a service's own `url` (doze.hcl; `doze_config::url`), said for the views: the block's template
//! with the address the zone granted, the variable `doze env` gives it under, and the client `doze connect` runs for
//! what the URL speaks. A module answers all three itself; a block that writes a `url` is given them here, once, and
//! every surface reads them from its view as it reads a module's.

use crate::Labels;
use crate::container::name_of;
use crate::view::{ClientTemplate, Inside};
use doze_config::Instance;
use doze_module_proto::msg::hints::ClientCommand;
use doze_order::Keyed;
use doze_runspec::known::Client;
use std::collections::BTreeMap;

/// Sets what `i`'s own `url` says on `l`, for an instance whose main listener clients reach at `address` (its
/// `.doze` name and port with names on, 127.0.0.1 and its port with names off). Nothing for a block without one.
pub(crate) fn say(l: &mut Labels, i: &Instance, address: &str) {
    let url = doze_config::url::at(&i.url, address);
    if url.is_empty() {
        return;
    }
    l.env_var = env_var(&i.name);
    l.env = BTreeMap::from([(l.env_var.clone(), url.clone())]);
    if let Some(t) = client(&url) {
        l.client = t.cmd.program.clone();
        l.connect = Some(t);
    }
    l.url_shown = i.url_shown(address).unwrap_or_default();
    (l.url, l.own_url) = (url, true);
}

/// Says where the client of `i`, when it is a container with one, is found in the containers engine: the container of
/// the stack `stack`, or the shared one it uses, which is another daemon's. Its image most often has the client in the
/// version that fits.
pub(crate) fn from_inside(l: &mut Labels, i: &Instance, stack: &str) {
    let Some(t) = l.connect.as_mut() else {
        return;
    };
    let port = |i: &Instance| i.container().map(|c| c.port);
    let (container, port) = match i.shared() {
        Some(s) => {
            let own = s.settings.instance(&s.name).ok();
            let name = name_of(doze_projects::shared::NAME, &s.name);
            (name, own.as_ref().and_then(port))
        }
        None => (name_of(stack, &i.name), port(i)),
    };
    let port = port.filter(|p| *p > 0);
    t.inside = port.map(|port| Inside { container, port });
}

/// The variable a block's `url` is given under: its name in capitals with `_URL` (`db` → `DB_URL`, `app-cache` →
/// `APP_CACHE_URL`). A module names its own (`DATABASE_URL`); a block's url speaks nothing doze knows a name for.
pub(crate) fn env_var(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c.to_ascii_uppercase() {
            u @ ('A'..='Z' | '0'..='9') => u,
            _ => '_',
        })
        .collect();
    out.push_str("_URL");
    out
}

/// The client for what `url` speaks, when one is known for its scheme, signed in as the URL says: its user and
/// database, and the options of its query that the client has a place for, are the template's own values, and its
/// password is read from the URL when the client is rendered.
fn client(url: &str) -> Option<ClientTemplate> {
    let client = Client::for_scheme(&doze_config::url::scheme(url)?)?;
    // What another client reads after a `;`, one of this kind reads in the query.
    let url = &match client.database_option() {
        Some(_) => crate::client::semicolons(url),
        None => url.to_owned(),
    };
    let user = crate::client::user(url);
    let database = client
        .database_option()
        .map(|name| crate::client::query(url, name))
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| crate::client::database(url));
    let (options, asked): (Vec<_>, Vec<_>) = client
        .query_options()
        .iter()
        .map(|o| (*o, (o.name, crate::client::query(url, o.name))))
        .filter(|(_, (_, value))| !value.is_empty())
        .unzip();
    let cmd = client.command(!user.is_empty(), &options, !database.is_empty());
    let own = |s: &[&str]| s.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    Some(ClientTemplate {
        cmd: ClientCommand {
            program: cmd.program.to_owned(),
            args: own(&cmd.args),
            env: cmd
                .env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .keyed(),
            fallbacks: own(&cmd.fallbacks),
        },
        url: url.to_owned(),
        extras: [("user", user), ("database", database)]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .chain(asked)
            .map(|(k, v)| (k.to_owned(), v))
            .keyed(),
        inside: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(name: &str, url: &str) -> Instance {
        Instance {
            name: name.into(),
            url: url.into(),
            ..Instance::default()
        }
    }

    fn said(name: &str, url: &str, address: &str) -> Labels {
        let mut l = Labels {
            endpoint: address.into(),
            ..Labels::default()
        };
        say(&mut l, &instance(name, url), address);
        l
    }

    #[test]
    fn the_host_is_the_name_with_names_on_and_loopback_with_names_off() {
        let t = "postgres://shop:shop@$HOST:$PORT/shop";
        let on = said("db", t, "db.shop.doze:5432");
        assert_eq!(on.url, "postgres://shop:shop@db.shop.doze:5432/shop");
        let off = said("db", t, "127.0.0.1:15432");
        assert_eq!(off.url, "postgres://shop:shop@127.0.0.1:15432/shop");
        for l in [on, off] {
            assert!(l.own_url);
            assert_eq!(l.env_var, "DB_URL");
            assert_eq!(
                l.env,
                BTreeMap::from([("DB_URL".to_owned(), l.url.clone())])
            );
        }
    }

    #[test]
    fn a_block_without_url_is_left_as_it_was() {
        let mut l = Labels {
            url: "http://web.shop.doze:8081".into(),
            ..Labels::default()
        };
        let before = l.clone();
        say(&mut l, &instance("web", ""), "web.shop.doze:8081");
        assert_eq!(l, before);
        // An address with no host and port (a socket, none) fills nothing in: no half-made URL.
        say(&mut l, &instance("web", "x://$HOST:$PORT"), "");
        assert_eq!(l, before);
    }

    #[test]
    fn the_variable_is_the_blocks_name_in_capitals() {
        assert_eq!(env_var("db"), "DB_URL");
        assert_eq!(env_var("app-cache.2"), "APP_CACHE_2_URL");
    }

    /// The client is chosen by the scheme, dials the address the view says, and is given the password in its own
    /// variable, never in an argument.
    #[test]
    fn the_scheme_chooses_the_client_and_the_password_stays_out_of_its_arguments() {
        let l = said(
            "db",
            "postgres://shop:s3cret@$HOST:$PORT/shop",
            "db.shop.doze:5432",
        );
        assert_eq!(l.client, "psql");
        let c = crate::view::connect(&l).unwrap();
        assert_eq!(c.program, "psql");
        assert_eq!(
            c.args,
            [
                "-h",
                "db.shop.doze",
                "-p",
                "5432",
                "-U",
                "shop",
                "-d",
                "shop"
            ]
        );
        assert_eq!(
            c.env,
            BTreeMap::from([("PGPASSWORD".to_owned(), "s3cret".to_owned())])
        );
        assert!(!c.args.iter().any(|a| a.contains("s3cret")));

        // No user, no password: neither is given, and the database is the path.
        let l = said("cache", "valkey://$HOST:$PORT/2", "127.0.0.1:6379");
        let c = crate::view::connect(&l).unwrap();
        assert_eq!(
            (c.program.as_str(), c.fallbacks.as_slice()),
            ("valkey-cli", ["redis-cli".to_owned()].as_slice())
        );
        assert_eq!(c.args, ["-h", "127.0.0.1", "-p", "6379", "-n", "2"]);
        assert!(c.env.is_empty());

        let l = said("cache", "redis://:pw@$HOST:$PORT", "127.0.0.1:6379");
        let c = crate::view::connect(&l).unwrap();
        assert_eq!(c.program, "redis-cli");
        assert_eq!(c.args, ["-h", "127.0.0.1", "-p", "6379"]);
        assert_eq!(c.env["REDISCLI_AUTH"], "pw");
    }

    /// What a URL's query says about signing in reaches the client: without `authSource` mongosh looks for the user in
    /// the database it opens, where the official image did not make it.
    #[test]
    fn the_querys_options_for_signing_in_reach_the_client() {
        let l = said(
            "db",
            "mongodb://root:s3cret@$HOST:$PORT/shop?directConnection=true&authSource=admin",
            "127.0.0.1:27017",
        );
        let c = crate::view::connect(&l).unwrap();
        assert_eq!(
            c.args,
            [
                "--host",
                "127.0.0.1",
                "--port",
                "27017",
                "-u",
                "root",
                "--authenticationDatabase",
                "admin",
                "shop"
            ]
        );
        assert!(c.env.is_empty());

        let l = said(
            "db",
            "postgres://u:pw@$HOST:$PORT/shop?sslmode=disable&options=-c%20search_path%3Dapp&x=1",
            "127.0.0.1:5432",
        );
        let c = crate::view::connect(&l).unwrap();
        assert_eq!(c.args.last().map(String::as_str), Some("shop"));
        assert_eq!(
            c.env,
            BTreeMap::from(
                [
                    ("PGPASSWORD", "pw"),
                    ("PGSSLMODE", "disable"),
                    ("PGOPTIONS", "-c search_path=app"),
                ]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
            )
        );

        // Given empty, or not one the client has a place for: as if it were not there.
        for t in [
            "mongodb://$HOST:$PORT/?authSource=&tls=false",
            "redis://$HOST:$PORT?authSource=admin",
        ] {
            let c = crate::view::connect(&said("db", t, "127.0.0.1:1")).unwrap();
            assert_eq!(c.args.len(), 4, "{t}: {:?}", c.args);
        }
    }

    /// SQL Server's drivers write the database in the query, and Prisma and JDBC all of it after semicolons.
    #[test]
    fn sql_server_is_signed_in_to_however_its_url_is_written() {
        for (t, args) in [
            (
                "sqlserver://sa:p%40ss@$HOST:$PORT?database=shop&encrypt=true",
                vec!["-U", "sa", "-d", "shop"],
            ),
            (
                "sqlserver://$HOST:$PORT;database=shop;user=sa;password=p@ss;trustServerCertificate=true",
                vec!["-U", "sa", "-d", "shop"],
            ),
            (
                "mssql://sa:p%40ss@$HOST:$PORT/shop",
                vec!["-U", "sa", "-d", "shop"],
            ),
            ("sqlserver://sa:p%40ss@$HOST:$PORT", vec!["-U", "sa"]),
        ] {
            let c = crate::view::connect(&said("db", t, "127.0.0.1:1433")).unwrap();
            assert_eq!(c.program, "sqlcmd", "{t}");
            assert_eq!(c.args[..3], ["-S", "127.0.0.1,1433", "-C"], "{t}");
            assert_eq!(c.args[3..], args, "{t}");
            assert_eq!(c.env["SQLCMDPASSWORD"], "p@ss", "{t}");
        }
    }

    #[test]
    fn a_scheme_with_no_known_client_has_the_url_and_no_client() {
        for t in [
            "amqp://guest:guest@$HOST:$PORT",
            "http://$HOST:$PORT/ui",
            "jdbc:postgresql://$HOST:$PORT/x",
        ] {
            let l = said("q", t, "q.shop.doze:5672");
            assert!(!l.url.is_empty() && l.own_url, "{t}");
            assert_eq!((l.connect.as_ref(), l.client.as_str()), (None, ""), "{t}");
        }
    }

    /// Where binding moved the instance (its name's address), the client dials there, as a module's does.
    #[test]
    fn the_client_dials_the_endpoint_binding_set() {
        let mut l = said("db", "postgres://$HOST:$PORT", "db.shop.doze:5432");
        l.endpoint = "198.19.29.239:5432".into();
        let c = crate::view::connect(&l).unwrap();
        assert_eq!(c.args, ["-h", "198.19.29.239", "-p", "5432"]);
    }
}
