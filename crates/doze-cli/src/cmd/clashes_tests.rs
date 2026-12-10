#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;

fn cfg(name: &str, body: &str) -> Config {
    let dir = std::env::temp_dir();
    let src = format!("stack = \"{name}\"\n{body}");
    Loader::process(&dir)
        .parse_shape(&src, &dir.join(format!("{name}.hcl")))
        .unwrap()
}

/// market's mailpit, as doze-examples has it: a fixed SMTP port and a console its command is told to serve on.
fn market() -> Config {
    cfg(
        "market",
        "service \"mailpit\" {\n  run = \"./mailpit --smtp $HOST:$PORT --listen 127.0.0.1:8025\"\n  port = 2525\n  console = \"http://127.0.0.1:8025\"\n}\n",
    )
}

fn post(mail: &str) -> Config {
    cfg(
        "post",
        &format!(
            "defaults {{\n  names = true\n}}\ncontainer \"mail\" {{\n  image = \"axllent/mailpit:v1.34.1\"\n  port = 8025\n{mail}}}\n"
        ),
    )
}

#[test]
fn what_a_stack_fixes() {
    let m = fixed(&market());
    let got: Vec<_> = m.iter().map(|c| (c.port, c.why.as_str())).collect();
    assert_eq!(
        got,
        [
            (2525, "port = 2525"),
            (8025, "console = \"http://127.0.0.1:8025\"")
        ]
    );
    assert!(
        fixed(&post("")).is_empty(),
        "names on: a container's port is its image's, reached by name"
    );
    let p = fixed(&post("  host_port = 8025\n"));
    assert_eq!((p[0].port, p[0].why.as_str()), (8025, "host_port = 8025"));
    let off = cfg(
        "off",
        "container \"web\" {\n  image = \"nginx\"\n  port = 8080\n}\n",
    );
    assert_eq!(fixed(&off)[0].why, "port = 8080 (names off)");
}

#[test]
fn two_stacks_on_one_port_are_a_clash_with_a_fix() {
    let mut claims = fixed(&market());
    claims.extend(fixed(&post("  host_port = 8025\n")));
    let lines = said(&claims, 2, 0);
    assert_eq!(lines.len(), 1);
    let c = &lines[0];
    assert_eq!(c.name, "ports: 127.0.0.1:8025");
    assert_eq!(c.state, State::Warn);
    assert_eq!(
        c.detail,
        "market's mailpit (console = \"http://127.0.0.1:8025\") and post's mail (host_port = 8025) both fix 127.0.0.1:8025: whichever stack starts second cannot listen there"
    );
    assert!(
        c.fix
            .as_deref()
            .unwrap()
            .starts_with("give one of them another port")
    );
    // Under the rule a container without host_port takes no 127.0.0.1 port: no clash.
    let mut claims = fixed(&market());
    claims.extend(fixed(&post("")));
    let lines = said(&claims, 2, 1);
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (
            lines[0].name.as_str(),
            lines[0].state,
            lines[0].detail.as_str()
        ),
        (
            "ports",
            State::Ok,
            "no two stacks fix the same 127.0.0.1 port (2 stacks read); 1 could not be read"
        )
    );
    // One stack's two blocks on one port are its config's to refuse, not a clash between stacks.
    let mut same = fixed(&market());
    same.extend(fixed(&market()));
    assert_eq!(said(&same, 1, 0)[0].name, "ports");
}

#[test]
fn loopback_ports() {
    for (addr, want) in [
        ("http://127.0.0.1:8025", Some(8025)),
        ("http://localhost:3000/admin", Some(3000)),
        ("[::1]:5432", Some(5432)),
        ("127.0.0.1:0", None),
        ("http://mail.post.doze:8025", None),
        ("", None),
        ("unix:/tmp/s.sock", None),
    ] {
        assert_eq!(loopback_port(addr), want, "{addr}");
    }
}
