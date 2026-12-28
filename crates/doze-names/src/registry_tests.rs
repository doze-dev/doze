//! The Go package's registry, allocator, subtree, stack, format and domain tests, ported one for one (each cites its
//! Go name). They run on the loopback network unless they say otherwise, so they mean the same on a Mac as on Linux.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use super::*;
use crate::domains::{lookup_domain, route_domain, route_domains, valid_domain};
use crate::pool::{LOOPBACK, VIRTUAL};
use crate::{Error, Name, Tier};
use std::process::{Child, Command, Stdio};

pub(crate) fn home() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let i = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("doze-names-{}-{i}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub(crate) fn reg(home: &Path, owner: &str) -> Registry {
    let mut r = Registry::open(home, owner);
    r.net = LOOPBACK;
    r
}

/// Runs `start` (a test starting a process) apart from a free port's socket, where the resolver is built
/// ([`crate::resolver::apart_from_free_ports`]); with `claim` alone no test opens one.
pub(crate) fn apart<T>(start: impl FnOnce() -> T) -> T {
    #[cfg(feature = "serve")]
    {
        crate::resolver::apart_from_free_ports(start)
    }
    #[cfg(not(feature = "serve"))]
    {
        start()
    }
}

/// A living process that is not this one, killed when dropped.
pub(crate) struct Other(pub(crate) Child);

impl Other {
    pub(crate) fn spawn() -> Other {
        // Apart from a free port's socket, which it would otherwise keep for its minute (macOS).
        let child = apart(|| {
            if cfg!(windows) {
                Command::new("ping")
                    .args(["-n", "60", "127.0.0.1"])
                    .stdout(Stdio::null())
                    .spawn()
            } else {
                Command::new("sleep").arg("60").spawn()
            }
        });
        Other(child.unwrap())
    }
    pub(crate) fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A pid that has exited and been reaped.
fn dead_pid() -> u32 {
    let mut c = Other::spawn();
    let pid = c.pid();
    let _ = c.0.kill();
    let _ = c.0.wait();
    pid
}

#[test]
fn apex_address_is_fixed() {
    // Go: TestApexAddressIsFixed. These go into /etc/hosts at setup; moving one strands every machine set up.
    let r = reg(&home(), "doze-aws");
    for (service, want) in [("aws", "127.0.0.2"), ("kafka", "127.0.0.3")] {
        assert_eq!(r.claim(&Name::apex(service)).unwrap().ip.to_string(), want);
    }
}

#[test]
fn apex_name_is_first_come_and_names_the_holder() {
    // Go: TestApexNameIsFirstComeAndNamesTheHolder.
    let h = home();
    reg(&h, "doze-aws").claim(&Name::apex("aws")).unwrap();
    let other = Other::spawn();
    let mut second = reg(&h, "doze");
    second.pid = other.pid();
    match second.claim(&Name::apex("aws")) {
        Err(Error::Held { pid, owner, .. }) => {
            assert_eq!((pid, owner.as_str()), (std::process::id(), "doze-aws"))
        }
        other => panic!("second claim = {other:?}, want Held"),
    }
    // The loser's qualified name is unaffected: losing the apex race costs nothing functional.
    second.claim(&Name::qualified("cloud", "shop")).unwrap();
}

#[test]
fn dead_holder_is_pruned() {
    // Go: TestDeadHolderIsPruned. A kill -9 runs no shutdown hook.
    let h = home();
    let mut ghost = reg(&h, "doze-aws");
    ghost.pid = dead_pid();
    ghost.claim(&Name::apex("aws")).unwrap();
    let lease = reg(&h, "doze-kafka").claim(&Name::apex("aws")).unwrap();
    assert_eq!(lease.ip.to_string(), "127.0.0.2");
}

#[test]
fn resolve_answers_every_peers_names() {
    // Go: TestResolveAnswersEveryPeersNames. The property the design rests on.
    let h = home();
    let aws = reg(&h, "doze-aws");
    aws.claim(&Name::apex("aws")).unwrap();
    let kafka = reg(&h, "doze-kafka");
    kafka.claim(&Name::apex("kafka")).unwrap();
    assert_eq!(kafka.resolve("aws.doze").unwrap().to_string(), "127.0.0.2");
    assert_eq!(aws.resolve("kafka.doze").unwrap().to_string(), "127.0.0.3");
    assert!(
        aws.resolve("AWS.Doze.").is_some(),
        "case and the trailing dot, as resolvers receive names"
    );
    assert!(aws.resolve("nope.doze").is_none());
    assert!(aws.resolve("example.com").is_none());
}

#[test]
fn release_frees_the_name() {
    // Go: TestReleaseFreesTheName.
    let h = home();
    let r = reg(&h, "doze-aws");
    r.claim(&Name::apex("aws")).unwrap().release().unwrap();
    assert!(r.resolve("aws.doze").is_none());
    let other = Other::spawn();
    let mut o = reg(&h, "doze");
    o.pid = other.pid();
    o.claim(&Name::apex("aws")).unwrap();
}

#[test]
fn qualified_addresses_are_stable_and_distinct() {
    // Go: TestQualifiedAddressesAreStableAndDistinct.
    let r = reg(&home(), "doze");
    let a = r.claim(&Name::qualified("cloud", "shop")).unwrap();
    let b = r.claim(&Name::qualified("cache", "shop")).unwrap();
    assert_ne!(a.ip, b.ip);
    for ip in [a.ip.to_string(), b.ip.to_string()] {
        assert!(
            !["192.0.2.53", "127.0.0.2", "127.0.0.3"].contains(&ip.as_str()),
            "{ip}"
        );
    }
    let c = reg(&home(), "doze")
        .claim(&Name::qualified("cloud", "shop"))
        .unwrap();
    assert_eq!(
        c.ip, a.ip,
        "the same name lands on the same address with nothing persisted"
    );
}

#[test]
fn unknown_apex_service_is_refused() {
    // Go: TestUnknownApexServiceIsRefused.
    assert!(matches!(
        reg(&home(), "doze").claim(&Name::apex("mystery")),
        Err(Error::NoApexAddress(_))
    ));
}

#[test]
fn the_pool_is_wide_and_a_name_keeps_its_address() {
    // Go: TestThePoolIsWideAndANameKeepsItsAddress.
    let r = reg(&home(), "doze");
    let mut seen = std::collections::BTreeSet::new();
    let mut beyond = false;
    for i in 0..300 {
        let lease = r
            .claim(&Name::qualified(&format!("svc{i}"), "shop"))
            .unwrap();
        let off = LOOPBACK.offset(lease.ip).unwrap();
        assert!(
            off >= 10 && off & 0xff != 0 && off & 0xff != 255,
            "{}",
            lease.ip
        );
        assert!(seen.insert(lease.ip), "{} handed out twice", lease.ip);
        beyond |= off > 255;
    }
    assert!(
        beyond,
        "300 services all fit in 127.0.0.x: the block is not being used"
    );
}

#[test]
fn no_setup_still_names_an_address_and_a_mac_uses_198_19() {
    // Go: TestNoSetupStillNamesAnAddress (the address part) and TestANameHasTheSameOffsetOnBothSystems.
    let mut r = reg(&home(), "doze");
    r.net = VIRTUAL;
    let a = r.claim(&Name::qualified("db", "shop")).unwrap();
    assert_eq!(&a.ip.octets()[..2], &[198, 19]);
    let b = reg(&home(), "doze")
        .claim(&Name::qualified("db", "shop"))
        .unwrap();
    assert_eq!(VIRTUAL.offset(a.ip), LOOPBACK.offset(b.ip));
}

#[test]
fn a_released_address_is_reused_and_claim_at_refuses_one_in_use() {
    // Go: TestAReleasedAddressIsReused and TestClaimAtRefusesAnAddressInUse.
    let r = reg(&home(), "doze");
    let db = r.claim(&Name::qualified("db", "shop")).unwrap();
    match r.claim_at(&Name::qualified("cache", "shop"), db.ip) {
        Err(Error::AddrTaken { host, .. }) => assert_eq!(host, "db.shop.doze"),
        other => panic!("{other:?}"),
    }
    r.claim_at(&Name::qualified("db", "shop"), db.ip).unwrap();
    r.claim_at(
        &Name::qualified("cache", "shop"),
        "127.0.0.200".parse().unwrap(),
    )
    .unwrap();
    db.release().unwrap();
    r.claim_at(&Name::qualified("new", "shop"), db.ip).unwrap();
}

#[test]
fn claim_at_shares_the_loopback_address() {
    // Go: TestClaimAtSharesTheLoopbackAddress. 127.0.0.1 is shared on purpose, on either network.
    for net in [LOOPBACK, VIRTUAL] {
        let mut r = reg(&home(), "doze");
        r.net = net;
        for svc in ["db", "cache", "api"] {
            r.claim_at(&Name::qualified(svc, "shop"), "127.0.0.1".parse().unwrap())
                .unwrap();
        }
    }
}

#[test]
fn a_program_may_share_an_address_between_its_own_names() {
    // Go: TestAProgramMayShareAnAddressBetweenItsOwnNames.
    let h = home();
    let aws = reg(&h, "doze-aws")
        .claim(&Name::qualified("aws", "shop"))
        .unwrap();
    let twin = Name {
        host: format!("sync-{}", aws.name.host),
        tier: Tier::Qualified,
    };
    aws.twin(&twin).unwrap();
    let other = Other::spawn();
    let mut o = reg(&h, "doze");
    o.pid = other.pid();
    assert!(matches!(
        o.claim_at(&Name::qualified("cache", "shop"), aws.ip),
        Err(Error::AddrTaken { .. })
    ));
}

#[test]
fn an_exact_name_answers_for_itself_and_a_typo_under_it_stays_unknown() {
    // The containers index (`containers.doze`) is claimed exact: `dbb.containers.doze` must stay NXDOMAIN for psql,
    // while a container's own name keeps the names under it.
    let r = reg(&home(), "doze-containers");
    let index = Name {
        host: "containers.doze".into(),
        tier: Tier::Qualified,
    };
    let lease = r.claim(&index).unwrap();
    lease.exact().unwrap();
    let web = r.claim(&Name::qualified("web", "containers")).unwrap().ip;
    assert_eq!(r.resolve("containers.doze"), Some(lease.ip));
    assert_eq!(r.resolve("CONTAINERS.doze."), Some(lease.ip));
    assert_eq!(r.resolve("dbb.containers.doze"), None);
    assert_eq!(r.resolve("x.dbb.containers.doze"), None);
    assert_eq!(r.resolve("api.web.containers.doze"), Some(web));
    assert!(r.lookup("dbb.containers.doze").is_none());
    // Claiming again (every start) keeps the mark.
    r.claim(&index).unwrap();
    assert!(r.snapshot()["containers.doze"].exact);
    assert_eq!(r.resolve("dbb.containers.doze"), None);
}

#[test]
fn a_registered_name_owns_its_subtree() {
    // Go: TestARegisteredNameOwnsItsSubtree. Names doze-aws mints at runtime cannot be claimed in advance.
    let r = reg(&home(), "doze-aws");
    let want = r.claim(&Name::qualified("aws", "harbour")).unwrap().ip;
    for host in [
        "aws.harbour.doze",
        "sqs.ap-south-1.aws.harbour.doze",
        "receipts.s3.us-east-1.aws.harbour.doze",
        "x70an6eshc.execute-api.ap-south-1.aws.harbour.doze",
        "AWS.HARBOUR.DOZE",
        "sqs.ap-south-1.aws.harbour.doze.",
    ] {
        assert_eq!(r.resolve(host), Some(want), "{host}");
    }
}

#[test]
fn an_unclaimed_name_still_fails() {
    // Go: TestAnUnclaimedNameStillFails. The walk must not make the resolver a catch-all.
    let r = reg(&home(), "doze-aws");
    r.claim(&Name::apex("aws")).unwrap();
    r.claim(&Name::qualified("aws", "harbour")).unwrap();
    for host in [
        "doze",
        "anything.doze",
        "kafka.doze",
        "aws.harbor.doze",
        "sqs.aws.harbor.doze",
        "aws.harbour.doze.evil.com",
        "harbour.doze",
    ] {
        assert_eq!(r.resolve(host), None, "{host} must stay NXDOMAIN");
    }
}

#[test]
fn the_most_specific_name_wins_and_the_front_door_follows_the_same_walk() {
    // Go: TestTheMostSpecificNameWins, TestTheFrontDoorFollowsTheSameWalk, TestURLForAnswersForASubdomain.
    let r = reg(&home(), "doze-aws");
    let apex = r.claim(&Name::apex("aws")).unwrap();
    let inst = r.claim(&Name::qualified("aws", "harbour")).unwrap();
    assert_ne!(apex.ip, inst.ip);
    assert_eq!(r.resolve("sqs.ap-south-1.aws.doze"), Some(apex.ip));
    assert_eq!(r.resolve("sqs.ap-south-1.aws.harbour.doze"), Some(inst.ip));
    inst.route("127.0.0.4:4566").unwrap();
    for host in [
        "aws.harbour.doze",
        "sqs.ap-south-1.aws.harbour.doze",
        "sqs.ap-south-1.aws.harbour.doze:80",
    ] {
        assert_eq!(
            r.front_target(host).as_deref(),
            Some("127.0.0.4:4566"),
            "{host}"
        );
    }
    assert_eq!(r.front_target("aws.harbor.doze"), None);
    let host = "sqs.ap-south-1.aws.harbour.doze";
    assert_eq!(
        r.url_for(host),
        Some(format!("http://{host}:4566")),
        "no front door: the port-ful form"
    );
    assert_eq!(r.url_for("aws.harbor.doze"), None);
}

#[test]
fn a_stack_name_belongs_to_one_project() {
    // Go: TestAStackNameBelongsToOneProject.
    let h = home();
    let first = reg(&h, "doze");
    let _held = first.claim_stack("shop", "/work/shop").unwrap();
    let daemon = Other::spawn();
    let mut other = reg(&h, "doze");
    other.pid = daemon.pid();
    match other.claim_stack("shop", "/elsewhere/shop") {
        Err(Error::StackTaken { dir, .. }) => assert_eq!(dir, "/work/shop"),
        x => panic!("{x:?}"),
    }
    other.claim_stack("shop", "/work/shop").unwrap();
    other.claim_stack("blog", "/elsewhere/blog").unwrap();
    assert!(
        !first.snapshot().contains_key("shop.doze"),
        "a stack claim is not a name"
    );
    assert_eq!(first.resolve("db.shop.doze"), None);
    let third_proc = Other::spawn();
    let mut third = reg(&h, "doze");
    third.pid = third_proc.pid();
    assert!(third.claim_stack("blog", "/third/blog").is_err());
}

#[test]
fn the_format_is_stamped_and_hidden_and_an_unstamped_file_is_read() {
    // Go: TestFormatIsStampedAndHidden, TestAnUnstampedFileIsRead.
    let h = home();
    let r = reg(&h, "doze");
    r.claim(&Name::qualified("db", "shop")).unwrap();
    let raw: BTreeMap<String, Entry> =
        serde_json::from_slice(&std::fs::read(r.path()).unwrap()).unwrap();
    let stamp = &raw[FORMAT_KEY];
    assert_eq!(
        (stamp.format, stamp.pid),
        (FORMAT_VERSION, i64::from(std::process::id()))
    );
    assert!(!r.snapshot().contains_key(FORMAT_KEY));
    assert_eq!(r.resolve("_format"), None);

    let old = home();
    let pid = std::process::id();
    let unstamped = format!(
        r#"{{"db.shop.doze":{{"ip":"127.0.0.20","pid":{pid},"owner":"doze","tier":"qualified"}}}}"#
    );
    std::fs::write(old.join(FILE_NAME), unstamped).unwrap();
    let r = reg(&old, "doze-aws");
    assert_eq!(r.resolve("db.shop.doze").unwrap().to_string(), "127.0.0.20");
    let raw: BTreeMap<String, Entry> =
        serde_json::from_slice(&std::fs::read(r.path()).unwrap()).unwrap();
    assert_eq!(raw[FORMAT_KEY].format, FORMAT_VERSION, "reading stamped it");
}

#[test]
fn a_newer_file_is_not_touched() {
    // Go: TestANewerFileIsNotTouched.
    let h = home();
    let newer = r#"{"_format":{"ip":"","pid":1,"owner":"doze","tier":"","format":99},"db.shop.doze":{"ip":"127.0.0.20","pid":1,"owner":"doze","tier":"qualified","shape":"something this build has never heard of"}}"#;
    std::fs::write(h.join(FILE_NAME), newer).unwrap();
    let r = reg(&h, "doze-aws");
    match r.claim(&Name::qualified("aws", "shop")) {
        Err(Error::NewerFormat { have, want, .. }) => {
            assert_eq!((have, want), (99, FORMAT_VERSION))
        }
        x => panic!("{x:?}"),
    }
    assert_eq!(std::fs::read_to_string(h.join(FILE_NAME)).unwrap(), newer);
    assert!(r.snapshot().is_empty());
}

#[test]
fn a_field_this_build_does_not_know_survives_its_write() {
    // Better than Go: Go dropped unknown fields on every rewrite (the cause of its `heal`).
    let h = home();
    let pid = std::process::id();
    let text = format!(
        r#"{{"db.shop.doze":{{"ip":"127.0.0.20","pid":{pid},"owner":"doze","tier":"qualified","shape":"round"}}}}"#
    );
    std::fs::write(h.join(FILE_NAME), text).unwrap();
    reg(&h, "doze-aws")
        .claim(&Name::qualified("aws", "shop"))
        .unwrap();
    let after = std::fs::read_to_string(h.join(FILE_NAME)).unwrap();
    assert!(after.contains(r#""shape": "round""#), "{after}");
}

#[test]
fn valid_domains_and_their_routes() {
    // Go: TestValidDomainAcceptsNamesUnderAPublicTLDAndRefusesTheRest, TestValidDomainRefusesWhatAShellOrAPathCouldMisread.
    for ok in [
        "dev.acme.com",
        "*.dev.acme.com",
        "app.acme.co.uk",
        "DEV.Acme.com.",
    ] {
        assert!(valid_domain(ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "acme",
        "localhost",
        "app.localhost",
        "web.shop.doze",
        "127.0.0.1",
        "a.*.com",
        "*.com",
        "under_score.com",
        "-dash.com",
        "dev.acme.com;rm",
        "dev.acme.com'x",
        "dev.acme.com$(id)",
        "../etc",
        "dev/acme.com",
        "dev.acme.com\n",
        "dev acme.com",
        "dev.acme.com\\x",
        "*.acme.com/x",
        "dev..acme.com",
        ".acme.com",
    ] {
        assert!(valid_domain(bad).is_err(), "{bad:?} accepted");
    }
    assert_eq!(route_domain("*.dev.acme.com"), "dev.acme.com");
    let routes = route_domains(&[
        "*.dev.acme.com".into(),
        "dev.acme.com".into(),
        "api.acme.com".into(),
    ]);
    assert_eq!(routes, ["api.acme.com", "dev.acme.com"]);
}

#[test]
fn a_domain_is_the_apps_twin_and_a_wildcard_owns_what_is_under_it() {
    // Go: TestADomainIsTheAppsTwinAndAnswersForItsSubtree, TestAWildcardOwnsTheNameUnderItAndOneLevelBelow (the
    // resolving half; the certificate half is the CA's, N3).
    let r = reg(&home(), "doze");
    let web = r.claim(&Name::qualified("web", "shop")).unwrap();
    let dom = web.twin(&Name::domain("dev.acme.com")).unwrap();
    let wild = web.twin(&Name::domain("*.dev.acme.com")).unwrap();
    dom.route("127.0.0.1:3000").unwrap();
    wild.route("127.0.0.1:3000").unwrap();
    assert_eq!(r.resolve("dev.acme.com"), Some(web.ip));
    assert_eq!(r.resolve("tenant.dev.acme.com"), Some(web.ip));
    assert!(r.resolve("deep.tenant.dev.acme.com").is_some());
    for nope in ["acme.com", "other.com", "nope.doze"] {
        assert_eq!(r.resolve(nope), None, "{nope}");
    }
    assert_eq!(
        r.front_target("tenant.dev.acme.com:443").as_deref(),
        Some("127.0.0.1:3000")
    );
    assert!(r.is_domain("dev.acme.com") && r.is_domain("x.dev.acme.com:80"));
    assert!(!r.is_domain("web.shop.doze") && !r.is_domain("other.com"));
    assert_eq!(r.domains(), ["*.dev.acme.com", "dev.acme.com"]);
    let m = r.snapshot();
    for h in ["tenant.dev.acme.com", "a.b.dev.acme.com"] {
        assert_eq!(
            lookup_domain(&m, h).map(|(_, o)| o).as_deref(),
            Some("*.dev.acme.com"),
            "{h}"
        );
    }
    assert_eq!(
        lookup_domain(&m, "dev.acme.com").map(|(_, o)| o).as_deref(),
        Some("dev.acme.com")
    );
    assert!(lookup_domain(&m, "acme.com").is_none());
    dom.release().unwrap();
    wild.release().unwrap();
    assert_eq!(r.resolve("dev.acme.com"), None);
    assert_eq!(r.resolve("tenant.dev.acme.com"), None);
}

#[test]
fn a_url_is_port_less_only_while_a_doze_front_door_holds_80() {
    // Go: URLFor's rule. Asked of the registry, not the network: a dial only proves something answers.
    let r = reg(&home(), "doze-aws");
    let lease = r.claim(&Name::qualified("aws", "harbour")).unwrap();
    lease.route("127.0.0.4:4566").unwrap();
    let host = "aws.harbour.doze";
    assert_eq!(r.url_for(host), Some(format!("http://{host}:4566")));
    r.claim_holder(crate::front::INGRESS_KEY, "0.0.0.0:80")
        .unwrap();
    assert_eq!(
        r.ingress_holder().map(|e| e.owner).as_deref(),
        Some("doze-aws")
    );
    assert_eq!(r.url_for(host), Some(format!("http://{host}")));
    r.claim_holder(crate::front::INGRESS_KEY, "127.0.0.1:18080")
        .unwrap();
    assert_eq!(
        r.url_for(host),
        Some(format!("http://{host}:18080")),
        "a moved front door keeps its port"
    );
    r.release_key(crate::front::INGRESS_KEY).unwrap();
    assert!(r.ingress_holder().is_none());
}

/// A stack's daemon, as another process: it claims, parks and is gone.
fn stopped_stack(h: &Path, hosts: &[&str]) -> Vec<Ipv4Addr> {
    let daemon = Other::spawn();
    let mut r = reg(h, "doze");
    r.pid = daemon.pid();
    let ips = hosts
        .iter()
        .map(|host| r.claim(&Name::qualified(host, "shop")).unwrap().ip)
        .collect();
    assert_eq!(r.park().unwrap(), hosts.len());
    drop(daemon);
    ips
}

#[test]
fn a_stopped_stacks_names_keep_resolving_until_it_is_back() {
    let h = home();
    let ips = stopped_stack(&h, &["db", "web"]);
    let peer = reg(&h, "doze-aws");
    assert_eq!(
        peer.resolve("db.shop.doze"),
        Some(ips[0]),
        "parked: same address"
    );
    assert_eq!(
        peer.resolve("api.web.shop.doze"),
        Some(ips[1]),
        "and owns its subtree, as it did"
    );
    assert!(
        peer.snapshot().is_empty(),
        "the front door, doctor and the daemon see no parked name"
    );
    assert_eq!(peer.resolve("nope.shop.doze"), None);

    // The stack comes back (another pid): its names are its own again, at the same addresses.
    let back = reg(&h, "doze");
    let lease = back.claim(&Name::qualified("db", "shop")).unwrap();
    assert_eq!(lease.ip, ips[0]);
    let e = &back.snapshot()["db.shop.doze"];
    assert_eq!((e.pid, e.parked), (i64::from(std::process::id()), 0));
    // A new name is not given a parked one's address.
    let other = back.claim(&Name::qualified("cache", "shop")).unwrap();
    assert!(!ips.contains(&other.ip));
}

#[test]
fn a_stack_with_twins_comes_back_at_its_own_address() {
    // A twin (`sync-aws.shop.doze` beside `aws.shop.doze`) is parked at the primary's address; the primary coming back
    // must not see it as taken and probe to another slot.
    let h = home();
    let daemon = Other::spawn();
    let mut r = reg(&h, "doze");
    r.pid = daemon.pid();
    let aws = r.claim(&Name::qualified("aws", "shop")).unwrap();
    aws.twin(&Name::qualified("sync-aws", "shop")).unwrap();
    assert_eq!(r.park().unwrap(), 2);
    drop(daemon);

    let back = reg(&h, "doze");
    let again = back.claim(&Name::qualified("aws", "shop")).unwrap();
    assert_eq!(again.ip, aws.ip, "the stack moved");
    assert_eq!(
        back.resolve("sync-aws.shop.doze"),
        Some(aws.ip),
        "its parked twin stays beside it until claimed again"
    );
    let twin = again.twin(&Name::qualified("sync-aws", "shop")).unwrap();
    assert_eq!(twin.ip, aws.ip);
    // The twin claimed first does not move the primary either.
    let h = home();
    let daemon = Other::spawn();
    let mut r = reg(&h, "doze");
    r.pid = daemon.pid();
    let aws = r.claim(&Name::qualified("aws", "shop")).unwrap();
    aws.twin(&Name::qualified("sync-aws", "shop")).unwrap();
    r.park().unwrap();
    drop(daemon);
    let back = reg(&h, "doze");
    back.claim_at(&Name::qualified("sync-aws", "shop"), aws.ip)
        .unwrap();
    let again = back.claim(&Name::qualified("aws", "shop")).unwrap();
    assert_eq!(again.ip, aws.ip);
}

#[test]
fn a_parked_name_yields_to_any_claim_and_expires() {
    let h = home();
    let ips = stopped_stack(&h, &["db", "web"]);
    // Any process may take a parked name: it is nobody's.
    let tool = reg(&h, "doze-aws");
    tool.claim(&Name::qualified("db", "shop")).unwrap();
    // An address asked for that a parked name has: the parked name goes, rather than two names on one address.
    let at = tool
        .claim_at(&Name::qualified("blog", "home"), ips[1])
        .unwrap();
    assert_eq!(at.ip, ips[1]);
    assert_eq!(tool.resolve("web.shop.doze"), None);

    // A day on, a parked name is pruned like a dead one.
    let h = home();
    stopped_stack(&h, &["db"]);
    let raw = std::fs::read_to_string(h.join(FILE_NAME)).unwrap();
    let mut m: BTreeMap<String, Entry> = serde_json::from_str(&raw).unwrap();
    m.get_mut("db.shop.doze").unwrap().parked = now_secs() - PARKED_FOR.as_secs() - 1;
    std::fs::write(h.join(FILE_NAME), serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(reg(&h, "doze").resolve("db.shop.doze"), None);
    let raw = std::fs::read_to_string(h.join(FILE_NAME)).unwrap();
    assert!(!raw.contains("db.shop.doze"), "pruned from the file: {raw}");
}

#[test]
fn only_names_with_an_address_of_their_own_are_parked() {
    // On a shared address a name is reached by its port, which another stack may take while this one is down; and a
    // domain outside the zone is the real one's while no stack serves it.
    let h = home();
    let daemon = Other::spawn();
    let mut r = reg(&h, "doze");
    r.pid = daemon.pid();
    r.claim_at(&Name::qualified("db", "shop"), Ipv4Addr::LOCALHOST)
        .unwrap();
    let own = r.claim(&Name::qualified("web", "shop")).unwrap();
    own.twin(&Name::domain("dev.acme.com")).unwrap();
    r.claim_stack("shop", "/src/shop").unwrap();
    assert_eq!(r.park().unwrap(), 1);
    drop(daemon);
    let peer = reg(&h, "doze-aws");
    assert_eq!(peer.resolve("web.shop.doze"), Some(own.ip));
    assert_eq!(peer.resolve("db.shop.doze"), None);
    assert_eq!(peer.resolve("dev.acme.com"), None);
    assert!(
        peer.claim_stack("shop", "/elsewhere/shop").is_ok(),
        "the stack name is not kept"
    );
}

#[test]
fn a_read_neither_locks_nor_writes_the_file() {
    // Every DNS question and front-door request reads the registry. A read used to rewrite it (and so wake the network
    // daemon); now only a read that has a dead entry to prune writes.
    let h = home();
    let r = reg(&h, "doze");
    r.claim(&Name::qualified("db", "shop")).unwrap();
    let id = |p: &Path| (doze_os::fs::file_id(p).unwrap(), std::fs::read(p).unwrap());
    let before = id(r.path());
    for _ in 0..20 {
        assert!(r.resolve("db.shop.doze").is_some());
        assert!(r.snapshot().contains_key("db.shop.doze"));
    }
    assert_eq!(id(r.path()), before, "a read replaced the file");
    assert!(
        !h.join("names.json.tmp").exists(),
        "a read wrote the temporary file"
    );

    // The first read that meets a dead holder's entry writes, once: nobody holds it from then on.
    let gone = Other::spawn();
    let mut dead = reg(&h, "doze");
    dead.pid = gone.pid();
    dead.claim(&Name::qualified("web", "shop")).unwrap();
    drop(gone);
    assert!(!r.snapshot().contains_key("web.shop.doze"));
    let after = id(r.path());
    let kept: BTreeMap<String, Entry> = serde_json::from_slice(&after.1).unwrap();
    assert!(
        kept.values().all(|e| e.pid != i64::from(dead.pid)),
        "{kept:?}"
    );
    assert!(r.resolve("web.shop.doze").is_some());
    assert_eq!(id(r.path()), after, "it wrote again");
}

#[test]
fn a_killed_programs_names_keep_resolving_for_a_moment_and_no_longer() {
    let h = home();
    let daemon = Other::spawn();
    let mut r = reg(&h, "doze");
    r.pid = daemon.pid();
    let ip = r.claim(&Name::qualified("db", "shared")).unwrap().ip;
    drop(daemon);

    let peer = reg(&h, "doze-aws");
    assert_eq!(peer.resolve("db.shared.doze"), Some(ip), "refused there");
    assert!(peer.snapshot().is_empty(), "nobody holds it");
    // Whoever takes its place is where it was.
    let back = reg(&h, "doze").claim(&Name::qualified("db", "shared"));
    let back = back.unwrap();
    assert_eq!(back.ip, ip);
    back.release().unwrap();

    // Nobody came back: the moment is over, by the clock in the file.
    let mut r = reg(&h, "doze");
    let daemon = Other::spawn();
    r.pid = daemon.pid();
    r.claim(&Name::qualified("db", "shared")).unwrap();
    drop(daemon);
    assert_eq!(peer.resolve("db.shared.doze"), Some(ip));
    let raw = std::fs::read_to_string(h.join(FILE_NAME)).unwrap();
    let mut m: BTreeMap<String, Entry> = serde_json::from_str(&raw).unwrap();
    m.get_mut("db.shared.doze").unwrap().parked -= KEPT_AFTER_A_KILL.as_secs() + 1;
    std::fs::write(h.join(FILE_NAME), serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(peer.resolve("db.shared.doze"), None);
}
