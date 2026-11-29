use super::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const ME: u32 = 501;
const T0: u64 = 1_800_000_000;

fn at(secs_after: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(T0 + secs_after)
}

fn cfg() -> Config {
    Config {
        uid: ME,
        port: 5323,
    }
}

/// The kinds of request line the gate can be handed, each with what the gate must make of it (with an allowed peer
/// and no rate limit in the way).
const LINES: &[(&str, &[u8], Result<Verb, Refusal>)] = &[
    ("reload", b"{\"verb\":\"reload\"}\n", Ok(Verb::Reload)),
    (
        "reload, no newline",
        br#"{"verb":"reload"}"#,
        Ok(Verb::Reload),
    ),
    (
        "reload, spaced",
        b" { \"verb\" : \"reload\" } \n",
        Ok(Verb::Reload),
    ),
    (
        "zone-route",
        b"{\"verb\":\"zone-route\"}\n",
        Ok(Verb::ZoneRoute),
    ),
    (
        "kick-netd",
        b"{\"verb\":\"kick-netd\"}\n",
        Ok(Verb::KickNetd),
    ),
    (
        "unknown verb",
        b"{\"verb\":\"shell\"}\n",
        Err(Refusal::UnknownVerb),
    ),
    (
        "verb in capitals",
        b"{\"verb\":\"RELOAD\"}\n",
        Err(Refusal::UnknownVerb),
    ),
    (
        "a path alongside",
        b"{\"verb\":\"zone-route\",\"path\":\"/etc/sudoers\"}\n",
        Err(Refusal::Malformed),
    ),
    (
        "an argument alongside",
        b"{\"verb\":\"kick-netd\",\"job\":\"system/com.apple.x\"}\n",
        Err(Refusal::Malformed),
    ),
    (
        "verb twice",
        b"{\"verb\":\"reload\",\"verb\":\"kick-netd\"}\n",
        Err(Refusal::Malformed),
    ),
    (
        "verb not a string",
        b"{\"verb\":1}\n",
        Err(Refusal::Malformed),
    ),
    ("no verb", b"{}\n", Err(Refusal::Malformed)),
    ("an array", b"[\"reload\"]\n", Err(Refusal::Malformed)),
    ("bare word", b"reload\n", Err(Refusal::Malformed)),
    ("empty", b"", Err(Refusal::Malformed)),
    (
        "two lines",
        b"{\"verb\":\"reload\"}\n{\"verb\":\"reload\"}\n",
        Err(Refusal::Malformed),
    ),
    (
        "not utf-8",
        b"{\"verb\":\"\xff\"}\n",
        Err(Refusal::Malformed),
    ),
    (
        "a NUL",
        b"{\"verb\":\"reload\x00\"}\n",
        Err(Refusal::Malformed),
    ),
];

fn lines() -> Vec<(&'static str, Vec<u8>, Result<Verb, Refusal>)> {
    let mut long = br#"{"verb":"reload"}"#.to_vec();
    long.extend(std::iter::repeat_n(b' ', MAX_REQUEST));
    let mut out: Vec<_> = LINES
        .iter()
        .map(|(n, l, r)| (*n, l.to_vec(), r.clone()))
        .collect();
    out.push(("too long", long, Err(Refusal::TooLong)));
    out
}

/// The peers a connection can come from, and whether each may ask.
const PEERS: [(&str, Option<u32>, bool); 5] = [
    ("the installed user", Some(ME), true),
    ("another user", Some(502), false),
    ("root", Some(0), false),
    ("nobody", Some(u32::MAX - 1), false),
    ("unknown", None, false),
];

/// The limiter's states: what was done before the request, and how long ago.
fn histories() -> Vec<(&'static str, Limiter)> {
    let mut full = Limiter::default();
    for i in 0..60 {
        full.record(Verb::Reload, at(1 + i * 50));
    }
    let mut busy_kick = Limiter::default();
    for i in 0..20 {
        busy_kick.record(Verb::KickNetd, at(1 + i * 100));
    }
    let one = |v: Verb, secs: u64| {
        let mut l = Limiter::default();
        l.record(v, at(secs));
        l
    };
    vec![
        ("nothing", Limiter::default()),
        ("a reload 2 s ago", one(Verb::Reload, 3598)),
        ("a reload 6 s ago", one(Verb::Reload, 3594)),
        ("a zone route 2 s ago", one(Verb::ZoneRoute, 3598)),
        ("a kick 6 s ago", one(Verb::KickNetd, 3594)),
        ("a kick 11 s ago", one(Verb::KickNetd, 3589)),
        ("60 reloads this hour", full),
        ("20 kicks this hour", busy_kick),
    ]
}

/// What the limiter must say for `verb` in history `h` at the request's time (3600 s after T0): the spec, written out.
fn rate_says(h: &str, verb: Verb) -> bool {
    matches!(
        (h, verb),
        ("a reload 2 s ago", Verb::Reload)
            | ("a zone route 2 s ago", Verb::ZoneRoute)
            | ("a kick 6 s ago", Verb::KickNetd)
            | ("60 reloads this hour", Verb::Reload)
            | ("20 kicks this hour", Verb::KickNetd)
    )
}

/// The gate's whole decision table: every peer × every kind of line × every rate history. Who is asked first (a peer
/// that may not ask is refused whatever it sent), then what (a line that is not exactly one known verb is refused
/// whatever the limiter says), then how often.
#[test]
fn the_gate_decides_every_case_as_the_table_says() {
    let now = at(3600);
    let mut cases = 0;
    for (who, peer, may) in PEERS {
        for (what, line, parsed) in lines() {
            for (hist, limiter) in histories() {
                let got = decide(peer, ME, &line, &limiter, now);
                let want = if !may {
                    Err(Refusal::Peer(peer))
                } else {
                    match &parsed {
                        Err(r) => Err(r.clone()),
                        Ok(v) if rate_says(hist, *v) => {
                            Err(Refusal::Rate(limiter.check(*v, now).unwrap_err()))
                        }
                        Ok(v) => Ok(*v),
                    }
                };
                assert_eq!(got, want, "{who} · {what} · {hist}");
                if let Err(Refusal::Rate(d)) = got {
                    assert!(
                        d > Duration::ZERO && d <= Duration::from_secs(3600),
                        "{who} · {what} · {hist}: {d:?}"
                    );
                }
                cases += 1;
            }
        }
    }
    assert_eq!(cases, PEERS.len() * lines().len() * histories().len());
}

#[test]
fn the_limits_hold_and_say_when_to_ask_again() {
    let mut l = Limiter::default();
    assert_eq!(l.check(Verb::Reload, at(0)), Ok(()));
    l.record(Verb::Reload, at(0));
    assert_eq!(l.check(Verb::Reload, at(1)), Err(Duration::from_secs(4)));
    assert_eq!(l.check(Verb::Reload, at(5)), Ok(()), "once per 5 s");
    assert_eq!(
        l.check(Verb::ZoneRoute, at(1)),
        Ok(()),
        "each verb has its own limit"
    );
    assert_eq!(l.check(Verb::KickNetd, at(1)), Ok(()));
    // 60 an hour: the 61st waits until the first is an hour old.
    let mut l = Limiter::default();
    for i in 0..60 {
        assert_eq!(l.check(Verb::Reload, at(i * 5)), Ok(()), "reload {i}");
        l.record(Verb::Reload, at(i * 5));
    }
    assert_eq!(
        l.check(Verb::Reload, at(300)),
        Err(Duration::from_secs(3300))
    );
    assert_eq!(l.check(Verb::Reload, at(3600)), Ok(()));
    // A kick waits 10 s, 20 an hour.
    let mut l = Limiter::default();
    l.record(Verb::KickNetd, at(0));
    assert_eq!(l.check(Verb::KickNetd, at(9)), Err(Duration::from_secs(1)));
    assert_eq!(l.check(Verb::KickNetd, at(10)), Ok(()));
    for (v, lim) in LIMITS {
        assert_eq!(limit(v), lim);
        assert!(
            lim.per_hour > 0 && lim.gap >= Duration::from_secs(5),
            "{v:?}"
        );
    }
    assert_eq!(
        limit(Verb::Reload),
        Limit {
            gap: Duration::from_secs(5),
            per_hour: 60
        }
    );
}

#[test]
fn the_limits_survive_an_exit_and_a_clock_set_back() {
    let mut l = Limiter::default();
    l.record(Verb::Reload, at(100));
    l.record(Verb::KickNetd, at(101));
    let text = l.text();
    assert_eq!(
        text,
        format!(
            "reload {}\nkick-netd {}\n",
            (T0 + 100) * 1000,
            (T0 + 101) * 1000
        )
    );
    let back = Limiter::from_text(&text, at(102));
    assert_eq!(back, l);
    assert!(
        back.check(Verb::Reload, at(102)).is_err(),
        "a new run remembers the last"
    );
    // Unreadable lines are dropped; so is anything over an hour old, and a time far ahead of now (a clock set back).
    let messy = format!(
        "reload x\nshell 1\n\nzone-route {}\nreload {}\nkick-netd {}\n",
        (T0 + 100) * 1000,
        (T0 + 100 + 7200) * 1000,
        T0 * 1000 - 3_700_000
    );
    let l = Limiter::from_text(&messy, at(110));
    assert_eq!(l.text(), format!("zone-route {}\n", (T0 + 100) * 1000));
    // Recording forgets what is over an hour old.
    let mut l = Limiter::default();
    l.record(Verb::Reload, at(0));
    l.record(Verb::Reload, at(4000));
    assert_eq!(l.text(), format!("reload {}\n", (T0 + 4000) * 1000));
}

#[test]
fn the_job_takes_a_uid_and_a_port_and_nothing_else() {
    let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        Config::from_args(&s(&["501", "5323"])),
        Some(Config {
            uid: 501,
            port: 5323
        })
    );
    for bad in [
        &[][..],
        &["501"],
        &["501", "0"],
        &["x", "5323"],
        &["501", "70000"],
        &["501", "5323", "/etc"],
    ] {
        assert_eq!(Config::from_args(&s(bad)), None, "{bad:?}");
    }
}

#[test]
fn only_doze_shaped_resolver_files_may_be_written_over() {
    assert!(doze_shaped("nameserver 127.0.0.1\nport 5323\n", 5323));
    assert!(doze_shaped("  port 5323\n nameserver 127.0.0.1\n\n", 5323));
    assert!(
        !doze_shaped("nameserver 127.0.0.1\nport 9999\n", 5323),
        "doze's, for another port: not this fixd's to write over"
    );
    assert!(
        !doze_shaped("nameserver 127.0.0.1\n", 5323),
        "no port: not this zone's"
    );
    for other in [
        "",
        "nameserver 10.0.0.1\n",
        "nameserver 127.0.0.1\nsearch_order 1\n",
        "domain doze\nnameserver 127.0.0.1\n",
        "port 5323\n",
        "nameserver 127.0.0.1\nport x\n",
    ] {
        assert!(!doze_shaped(other, 5323), "{other:?}");
    }
    assert_eq!(zone_route_text(5323), "nameserver 127.0.0.1\nport 5323\n");
}

/// What each verb does, through a fake machine, and the client against a server of the test's own.
#[path = "fixd_verbs_tests.rs"]
mod verbs;
