#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;

#[test]
fn the_address_a_bind_failure_names() {
    let cases = [
        (
            "mailpit not ready: exited during startup\ntime=… level=fatal msg=\"listen tcp 127.0.0.1:8025: bind: address already in use\"",
            Some(("127.0.0.1:8025", 8025)),
        ),
        (
            "Error: listen EADDRINUSE: address already in use :::3000",
            Some(("port 3000", 3000)),
        ),
        (
            "listen tcp 0.0.0.0:5432: bind: address already in use",
            Some(("port 5432", 5432)),
        ),
        (
            "Error: listen EADDRINUSE: address already in use localhost:4000",
            Some(("localhost:4000", 4000)),
        ),
        (
            "api not ready: exited during startup\npanic: at 10:30am",
            None,
        ),
        (
            "web cannot listen on [::1]:3000: Address already in use (os error 48)",
            Some(("[::1]:3000", 3000)),
        ),
        ("address already in use at 10:30am", None),
        ("address already in use :99999", None),
    ];
    for (text, want) in cases {
        let got = bind_failure(text);
        assert_eq!(got.as_ref().map(|(a, p)| (a.as_str(), *p)), want, "{text}");
    }
}

fn snap(stack: &str, views: &[(&str, i64, &str, &str)]) -> Snapshot {
    Snapshot {
        stack: stack.into(),
        instances: views
            .iter()
            .map(|(name, pid, endpoint, localhost)| InstanceView {
                name: (*name).into(),
                pid: *pid,
                endpoint: (*endpoint).into(),
                localhost: (*localhost).into(),
                ..InstanceView::default()
            })
            .collect(),
        ..Snapshot::default()
    }
}

#[test]
fn the_holder_is_named_as_doze_knows_it() {
    let post = snap(
        "post",
        &[
            ("mail", 0, "mail.post.doze", "127.0.0.1:8025"),
            ("push", 0, "push.post.doze", ""),
        ],
    );
    let shop = snap("shop", &[("api", 4242, "api.shop.doze", "")]);
    let others = vec![(Some(900), post), (Some(901), shop)];
    for (case, port, own, pid, want) in holders() {
        let got = holder(port, own, "market", pid.as_ref(), &others).map(|h| {
            assert_eq!(h.port, port, "{case}");
            (words(&h), h.own, h.stack, h.service, h.pid, h.command)
        });
        let want = want.map(|(w, own, st, sv, pid, c)| {
            (
                w.to_owned(),
                own,
                st.to_owned(),
                sv.to_owned(),
                pid,
                c.to_owned(),
            )
        });
        assert_eq!(got, want, "{case}");
    }
}

/// A port beside the main one is its instance's too, on 127.0.0.1 or at a name.
#[test]
fn a_port_beside_the_main_one_names_its_instance() {
    let port = |address: &str, localhost: &str| PortView {
        address: address.into(),
        localhost: localhost.into(),
        ..PortView::default()
    };
    let mut post = snap("post", &[("mail", 0, "mail.post.doze:1025", "")]);
    post.instances[0].ports = vec![
        port("127.0.0.1:8025", "127.0.0.1:8025"),
        port("mail.post.doze:9000", ""),
    ];
    let others = [(Some(900), post)];
    let pid = (900, "doze".to_owned());
    for (at, service) in [(8025, "mail"), (9000, "mail"), (7000, "")] {
        let h = holder(at, None, "shop", Some(&pid), &others).unwrap();
        assert_eq!((h.stack.as_str(), h.service.as_str()), ("post", service));
    }
}

/// What is said: in words; and as `held_by`, own, stack, service, pid, command.
type Want = Option<(
    &'static str,
    bool,
    &'static str,
    &'static str,
    i64,
    &'static str,
)>;

/// A case: its name, the port, this stack's own listener there, the process listening, what is said.
type Case = (
    &'static str,
    u16,
    Option<&'static str>,
    Option<(u32, String)>,
    Want,
);

fn holders() -> Vec<Case> {
    let daemon = || Some((900, "doze".to_owned()));
    vec![
        (
            "another stack's daemon listens there for one of its instances",
            8025,
            None,
            daemon(),
            Some(("post's mail", false, "post", "mail", 0, "")),
        ),
        (
            "another stack's daemon, for nothing it says it fronts there",
            9999,
            None,
            daemon(),
            Some(("the daemon of stack post", false, "post", "", 0, "")),
        ),
        (
            "another stack's process itself",
            3000,
            None,
            Some((4242, "node".to_owned())),
            Some(("shop's api", false, "shop", "api", 0, "")),
        ),
        (
            "this stack's own listener",
            8025,
            Some("mail"),
            None,
            Some(("market's mail (this stack)", true, "market", "mail", 0, "")),
        ),
        (
            "a process doze does not know",
            8080,
            None,
            Some((77, "nginx".to_owned())),
            Some(("nginx (pid 77)", false, "", "", 77, "nginx")),
        ),
        ("nothing listens there any more", 8080, None, None, None),
    ]
}

fn held(service: &str) -> HeldByView {
    HeldByView {
        address: "127.0.0.1:8025".into(),
        port: 8025,
        stack: "post".into(),
        service: service.into(),
        ..HeldByView::default()
    }
}

/// A view says who holds the port only while the failure this daemon explained is the instance's last; noting the
/// same line again keeps one answer, the newest.
#[test]
fn a_view_says_the_holder_of_its_own_failure_only() {
    let said = Said::default();
    let line = "127.0.0.1:8025 is held by post's mail";
    assert_eq!(said.of(""), None, "nothing said yet");
    said.note(line.into(), held("mail"));
    let failure = format!(
        "{line} (exited with status 1)
listen tcp 127.0.0.1:8025: bind: address already in use"
    );
    assert_eq!(said.of(&failure), Some(held("mail")));
    assert_eq!(
        said.of("exited with status 2"),
        None,
        "another failure is its last"
    );
    assert_eq!(said.of(""), None, "it runs");
    said.note(line.into(), held("smtp"));
    said.note(line.into(), held("smtp"));
    assert_eq!(said.of(&failure), Some(held("smtp")), "the newest answer");
    assert_eq!(said.0.lock().unwrap().len(), 1, "one line, one answer");
    for n in 0..KEPT + 5 {
        said.note(format!("port {n} is held by x (pid 1)"), held("x"));
    }
    assert_eq!(said.0.lock().unwrap().len(), KEPT, "the oldest go first");
    assert_eq!(said.of(&failure), None, "long gone");
}

/// Two folders with one stack name: "shop's db" alone would name this project's own.
#[test]
fn a_holder_of_the_same_stack_name_is_said_by_its_folder() {
    let mut its = snap("shop", &[("db", 0, "", "127.0.0.1:5432")]);
    its.dir = "/c/shop".into();
    let others = [(Some(7), its)];
    let pid = (7, "doze".to_owned());
    let held = holder(5432, None, "shop", Some(&pid), &others).unwrap();
    let here = Path::new("/c/shop-returns");
    assert_eq!(
        namesake(&held, "shop", here, &others).unwrap(),
        " in /c/shop, another project with this stack name"
    );
    assert_eq!(namesake(&held, "post", here, &others), None);
    let own = holder(5432, Some("db"), "shop", None, &others).unwrap();
    assert_eq!(namesake(&own, "shop", here, &others), None);
}

#[test]
fn listeners_from_lsof_and_ss() {
    let who = |at: &str, pid: u32, name: &str| (at.to_owned(), (pid, name.to_owned()));
    let all = parse_lsof(
        "p4242\ncdoze\nf20\nn127.0.0.1:3000\np9\ncnode\nf3\nn[::1]:3000\np8\nccolima\nf4\nn*:3000\n",
    );
    let want = [
        who("127.0.0.1", 4242, "doze"),
        who("[::1]", 9, "node"),
        who("*", 8, "colima"),
    ];
    assert_eq!(all, want);
    // Each address of a port may be another program's: the one asked for, else who has every one.
    for (at, pid) in [("127.0.0.1", 4242), ("[::1]", 9), ("db.shop.doze", 8)] {
        assert_eq!(nearest(at, all.clone()).map(|(p, _)| p), Some(pid), "{at}");
    }
    assert!(parse_lsof("").is_empty());
    // Whether somebody is at 127.0.0.1: (where they listen, ::1 counts) → whether.
    for (host, six, there) in [
        ("127.0.0.1", false, true),
        ("*", false, true),
        ("[::]", false, true),
        ("[::1]", true, true),
        ("[::1]", false, false),
        ("192.168.1.4", true, false),
        ("127.77.0.3", true, false),
        ("[fe80::1%en0]", true, false),
    ] {
        let one = vec![(host.to_owned(), (7, "node".to_owned()))];
        assert_eq!(on_localhost(six, one).is_some(), there, "{host} {six}");
    }
    assert_eq!(
        parse_ss("LISTEN 0 511 [::1]:8025 [::]:* users:((\"doze\",pid=7731,fd=20))"),
        Some(who("[::1]", 7731, "doze"))
    );
    assert_eq!(
        parse_ss("LISTEN 0 511 *:8025 *:* users:((\"x\",pid=0,fd=1))"),
        None
    );
}
