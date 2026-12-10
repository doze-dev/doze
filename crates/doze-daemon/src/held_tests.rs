use super::*;
use doze_control::InstanceView;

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
    let daemon = (900, "doze".to_owned());
    // Another stack's daemon listens there for one of its instances.
    assert_eq!(
        holder(8025, None, "market", Some(&daemon), &others).as_deref(),
        Some("post's mail")
    );
    // Its daemon, for nothing it says it fronts there.
    assert_eq!(
        holder(9999, None, "market", Some(&daemon), &others).as_deref(),
        Some("the daemon of stack post")
    );
    // Another stack's process itself.
    let api = (4242, "node".to_owned());
    assert_eq!(
        holder(3000, None, "market", Some(&api), &others).as_deref(),
        Some("shop's api")
    );
    // This stack's own listener.
    assert_eq!(
        holder(8025, Some("mail"), "market", None, &others).as_deref(),
        Some("market's mail (this stack)")
    );
    // A process doze does not know.
    let other = (77, "nginx".to_owned());
    assert_eq!(
        holder(8080, None, "market", Some(&other), &others).as_deref(),
        Some("nginx (pid 77)")
    );
    // Nothing listens there any more: nothing is claimed.
    assert_eq!(holder(8080, None, "market", None, &others), None);
}

#[test]
fn listeners_from_lsof_and_ss() {
    assert_eq!(
        parse_lsof("p4242\ncdoze\nf20\np9\ncother\n"),
        Some((4242, "doze".to_owned()))
    );
    assert_eq!(parse_lsof(""), None);
    assert_eq!(
        parse_ss("LISTEN 0 511 127.0.0.1:8025 *:* users:((\"doze\",pid=7731,fd=20))"),
        Some((7731, "doze".to_owned()))
    );
    assert_eq!(parse_ss("users:((\"x\",pid=0,fd=1))"), None);
}
