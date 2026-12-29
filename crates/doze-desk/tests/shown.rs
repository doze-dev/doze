//! A connection string with a secret in it, on the app's surfaces: each draws it as doze.hcl writes it
//! (`InstanceView::url_shown`), and what a Copy or an Open is given is the real one.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::expect_used,
    clippy::indexing_slicing
)] // test code

use doze_control::InstanceView;
use doze_desk::library::{Hints, library};
use doze_desk::overview::home;
use doze_desk::page::instance::instance_page;
use doze_desk::page::snippets::snippets;
use doze_desk::page::time::Zone;
use doze_desk::palette::{Ask, DoKind, Doing, Palette, RecentCommand, palette, remember};
use doze_desk::{Conn, StackKey, StackView};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const SECRET: &str = "s3cret";

/// `v`'s stack, running.
fn stack(v: &InstanceView) -> StackView {
    let mut st = StackView::new(StackKey::new("shown"));
    st.name = "shop".into();
    st.running = true;
    st.link.conn = Conn::Live;
    st.idle_timeout = Duration::from_secs(120);
    st.instances = Arc::new(vec![v.clone()]);
    st
}

/// A container whose url is `scheme` and signs in with a secret; `web`: a browser opens it.
fn view(scheme: &str, web: bool) -> InstanceView {
    let url = |pw: &str| format!("{scheme}://shop:{pw}@db.shop.doze:5432/shop");
    InstanceView {
        name: "db".into(),
        kind: "container".into(),
        state: "active".into(),
        domain: "db.shop.doze".into(),
        endpoint: "127.0.0.4:5432".into(),
        address: "db.shop.doze:5432".into(),
        url: url(SECRET),
        url_shown: url("${var.pw}"),
        open_url: if web { url(SECRET) } else { String::new() },
        env_var: "DB_URL".into(),
        pid: 1,
        declared: true,
        ..InstanceView::default()
    }
}

/// What the palette's rows do with a text, and the rest of the palette with those texts taken out.
fn texts(p: &mut Palette) -> Vec<Doing> {
    let mut out = Vec::new();
    for s in &mut p.sections {
        for r in &mut s.rows {
            let doings =
                std::iter::once(&mut r.doing).chain(r.acts.iter_mut().map(|a| &mut a.doing));
            for d in doings.filter(|d| matches!(d.kind, DoKind::Copy | DoKind::Open)) {
                out.push(d.clone());
                d.text.clear();
            }
        }
    }
    out
}

fn ask(query: &str, now: SystemTime) -> Ask<'_> {
    Ask {
        current: "",
        inst: "",
        scope: None,
        recent: &[],
        cmds: &[],
        query,
        now,
        extra: &[],
    }
}

#[test]
fn a_secret_is_drawn_as_it_is_written_and_handed_over_as_it_is() {
    let now = SystemTime::now();
    for (scheme, web) in [("postgres", false), ("redis", false), ("http", true)] {
        let v = view(scheme, web);
        let st = stack(&v);

        let page = instance_page(&st, "db", None, now, Zone::UTC);
        let row = page.connect.iter().find(|r| r.k == "URL").unwrap();
        assert_eq!(
            (row.v.as_str(), row.copy.as_str()),
            (v.url_shown.as_str(), v.url.as_str())
        );
        assert!(page.connect.iter().all(|r| !r.v.contains(SECRET)));
        for s in snippets(&page) {
            assert!(!s.drawn.contains(SECRET), "{s:?}");
            assert!(s.copied.contains(SECRET), "{s:?}");
        }

        let h = home(&st, now);
        let r = h.groups.iter().flat_map(|g| &g.rows).next().unwrap();
        assert_eq!(
            (r.address.as_str(), r.copied()),
            (v.url_shown.as_str(), v.url.as_str())
        );
        assert!(!r.addr.contains(SECRET));
        assert_eq!(r.url, v.open_url, "what a click opens");

        let lib = library(std::slice::from_ref(&st), &|_| None, Hints::default(), now);
        for a in &lib.stacks[0].addresses {
            assert!(
                !a.text.contains(SECRET) && !a.title().contains(SECRET),
                "{a:?}"
            );
        }
        assert!(!doze_control::address::shown(&v).contains(SECRET));

        for query in ["", "db", "copy db", "open db", "copy"] {
            let mut p = palette(std::slice::from_ref(&st), &ask(query, now));
            for d in texts(&mut p) {
                if d.text.contains(SECRET) {
                    assert!(d.secret, "{d:?}");
                    let kept = RecentCommand {
                        glyph: "⧉".into(),
                        label: "Copy db's URL".into(),
                        note: String::new(),
                        doing: d,
                    };
                    assert!(remember(&[], kept).is_empty(), "kept in the app's file");
                }
            }
            let drawn = serde_json::to_string(&p).unwrap();
            assert!(!drawn.contains(SECRET), "{query:?}: {drawn}");
        }
    }
}

/// The view as `doze status --json` and `doze why --json` print it.
#[test]
fn a_view_to_show_has_nothing_secret_in_it() {
    let mut v = view("http", true);
    v.env = [
        ("DB_URL".to_owned(), v.url.clone()),
        ("PGPASSWORD".to_owned(), SECRET.to_owned()),
    ]
    .into();
    v.connect = Some(doze_control::ClientView {
        program: "psql".into(),
        env: [("PGPASSWORD".to_owned(), SECRET.to_owned())].into(),
        ..doze_control::ClientView::default()
    });
    let shown = v.to_show();
    let text = serde_json::to_string(&shown).unwrap();
    assert!(!text.contains(SECRET), "{text}");
    assert_eq!(shown.env["DB_URL"], v.url_shown);
    assert_eq!(shown.open_url, v.url_shown);

    v.url_shown.clear();
    assert_eq!(v.to_show(), v, "nothing secret: as it is");
}
