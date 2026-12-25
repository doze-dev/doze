#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use crate::containers::fixtures::{day, evening};
use crate::hub::Options;

fn hub(engine: EngineSource) -> Hub {
    let mut o = Options::new(std::env::temp_dir().join("doze-desk-no-home"));
    o.engine = engine;
    Hub::new(o)
}

#[test]
fn a_fixed_state_is_what_pages_read_and_nothing_is_asked_of_it() {
    let h = hub(EngineSource::Fixed(Box::new(day())));
    assert_eq!(h.engine(), day());
    assert_eq!(
        h.engine_ask(Ask::Stop, "blog-db-1", false).unwrap_err(),
        "no containers engine is connected"
    );
    assert_eq!(
        h.engine_keep_warm(Some(300)).unwrap_err(),
        "no containers engine is connected"
    );
    assert_eq!(hub(EngineSource::Off).engine(), EngineState::default());
}

#[cfg(unix)]
#[test]
fn the_hub_dials_only_a_daemon_that_already_runs() {
    let run = std::env::temp_dir().join(format!("doze-desk-lock-{}", std::process::id()));
    std::fs::create_dir_all(&run).unwrap();
    let socket = run.join("engine.sock");
    use super::socket::daemon_runs;
    use crate::containers::Reach;
    assert!(!daemon_runs(&socket), "no lock file: no daemon");
    let held = std::fs::File::create(run.join("daemon.lock")).unwrap();
    assert!(
        !daemon_runs(&socket),
        "a lock nobody holds is a daemon that went"
    );
    held.try_lock().unwrap();
    assert!(daemon_runs(&socket));
    assert!(daemon_runs(&socket), "looking does not take the lock");
    held.unlock().unwrap();
    assert!(!daemon_runs(&socket));
    // A socket with a listener and no daemon behind it (launchd's) is never connected to.
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(socket.clone());
    let h = Hub::start(o);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        listener.accept().is_err(),
        "the hub connected to a socket no daemon serves"
    );
    // Set up (a socket there) and not running.
    assert_eq!(h.engine().reach, Reach::Stopped);
    drop(h);
    // No socket at all: no engine is set up.
    drop(listener);
    std::fs::remove_file(&socket).unwrap();
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(socket.clone());
    let h = Hub::start(o);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(h.engine().reach, Reach::NoEngine);
    drop(h);
    let _ = std::fs::remove_dir_all(&run);
}

#[test]
fn each_ask_is_one_operation_and_none_of_the_reads_is_a_wake() {
    assert_eq!(
        op(Ask::Start, "pg", false),
        Op::ContainerStart {
            container: "pg".into()
        }
    );
    assert_eq!(
        op(Ask::SleepEngine, "", true),
        Op::EngineStop {
            force: true,
            exit: false
        }
    );
    assert_eq!(
        op(Ask::Clean, "", false),
        Op::DiskReclaim {
            dry_run: false,
            volumes: false
        }
    );
    assert_eq!(op(Ask::WakeEngine, "", false), Op::EngineWake);
    assert_eq!(
        op(Ask::Sleep, "web", false),
        Op::ContainerSleep {
            container: "web".into(),
            if_unused: false,
        }
    );
    let evening = evening();
    assert!(evening.engine.is_some());
}

/// A stack's container's Sleep, Wake, Stop (its off) and Start (its on) are its stack's: with doze not running the
/// stack, said and not sent; a container of its own, a Compose one, a stack's Remove and Start of one that is up are
/// the engine's.
#[test]
fn a_stacks_sleep_and_wake_are_routed_to_its_stack_and_the_rest_to_the_engine() {
    let mut state = day();
    let mut asleep = crate::containers::fixtures::stack::post_mail(true).unwrap();
    asleep.name = "post-mail-asleep".into();
    state
        .containers
        .push(crate::containers::fixtures::stack::post_mail(false).unwrap());
    state.containers.push(asleep);
    let h = hub(EngineSource::Fixed(Box::new(state)));
    let down = "post-mail belongs to the stack post, and doze is not running it: nothing was sent. In post's folder: doze up";
    assert_eq!(
        h.stack_route(Ask::Sleep, "post-mail"),
        Some(Err(down.to_owned()))
    );
    assert_eq!(
        h.stack_route(Ask::Start, "post-mail"),
        None,
        "awake: no wake to route"
    );
    assert!(matches!(
        h.stack_route(Ask::Start, "post-mail-asleep"),
        Some(Err(_))
    ));
    let mut stopped = crate::containers::fixtures::stack::post_mail(false).unwrap();
    stopped.name = "post-mail-stopped".into();
    stopped.phase = doze_containers_client::control::ContainerPhase::Exited;
    let h = {
        let mut state = h.engine();
        state.containers.push(stopped);
        hub(EngineSource::Fixed(Box::new(state)))
    };
    for (ask, name) in [
        (Ask::Stop, "post-mail"),
        (Ask::Stop, "post-mail-asleep"),
        (Ask::Start, "post-mail-stopped"),
    ] {
        let said = h.stack_route(ask, name).unwrap().unwrap_err();
        assert!(
            said.contains("doze is not running it"),
            "{ask:?} {name}: {said}"
        );
    }
    assert!(
        !h.stack_off(&crate::containers::fixtures::stack::post_mail(true).unwrap()),
        "no stack runs"
    );
    for (ask, name) in [
        (Ask::Remove, "post-mail"),
        (Ask::Stop, "happy_kare"),
        (Ask::Start, "blog-db-1"),
        (Ask::Sleep, "happy_kare"),
        (Ask::Sleep, "blog-web-1"),
        (Ask::Start, "blog-db-1"),
        (Ask::Sleep, "nobody"),
    ] {
        assert_eq!(h.stack_route(ask, name), None, "{ask:?} {name}");
    }
}

/// The app's sleep or off of a stack's container is read again in the engine: one the engine still has awake is said
/// as not done, in doze-containers-view's words; asleep (or turned off and stopped) is done, as is a block that is no
/// container, another stack's, or one the engine cannot be read for.
#[test]
fn a_sleep_the_engine_did_not_follow_is_said() {
    use doze_containers_view::stack::StackVerb;
    let awake = crate::containers::fixtures::stack::post_mail(false).unwrap();
    let asleep = crate::containers::fixtures::stack::post_mail(true).unwrap();
    let known = [awake.clone()];
    let said = not_followed(&known, ("post", "mail", false), StackVerb::Sleep, |_| {
        Some(awake.clone())
    });
    assert_eq!(
        said.as_deref(),
        Some(
            "post-mail is still awake: its stack post said it put post-mail to sleep, but the containers engine still \
             runs it"
        )
    );
    // The owner's case: post's daemon predates following the engine.
    let older = not_followed(&known, ("post", "mail", true), StackVerb::Sleep, |_| {
        Some(awake.clone())
    });
    assert_eq!(
        older.as_deref(),
        Some(
            "post-mail is still awake: post's daemon is from an older doze and didn't see this container wake: bring \
             post down and up"
        )
    );
    assert!(
        not_followed(&known, ("post", "mail", false), StackVerb::Off, |_| Some(
            awake.clone()
        ))
        .is_some()
    );
    assert_eq!(
        not_followed(&known, ("post", "mail", false), StackVerb::Sleep, |_| Some(
            asleep.clone()
        )),
        None
    );
    assert_eq!(
        not_followed(&known, ("post", "mail", false), StackVerb::Sleep, |_| None),
        None
    );
    assert_eq!(
        not_followed(&known, ("post", "push", false), StackVerb::Sleep, |_| Some(
            awake.clone()
        )),
        None
    );
    assert_eq!(
        not_followed(&known, ("shop", "mail", false), StackVerb::Sleep, |_| Some(
            awake.clone()
        )),
        None
    );
}

/// A scripted engine whose VM sleeps, holding the day's images, two of them used by nothing; `real` is how it
/// answers the clean-up itself. Its lists are read once, on connecting.
#[cfg(unix)]
fn cleaning_engine(
    tag: &str,
    real: &serde_json::Value,
) -> (doze_containers_client::fake::FakeEngine, Hub) {
    use serde_json::json;
    let line = |on: &str, when: serde_json::Value, frames: serde_json::Value, repeat: bool| {
        json!({"on": on, "when": when, "frames": frames, "repeat": repeat}).to_string()
    };
    let gone = |dry: bool| {
        json!({"reclaimed": {"dry_run": dry, "bytes": 338u64 << 20, "images": [
            {"digest": format!("sha256:{}", "1".repeat(64)), "references": ["old/a:1"], "bytes": 169u64 << 20},
            {"digest": format!("sha256:{}", "2".repeat(64)), "references": ["old/b:1"], "bytes": 169u64 << 20},
        ]}})
    };
    let (asleep, all) = (evening(), day());
    let done = json!([{"ok": {"done": {}}}]);
    let script = [
        json!({"hello": {"proto": 1, "version": "0.1.5"}}).to_string(),
        line("engine.status", json!({}), json!([{"ok": {"engine": asleep.engine}}]), true),
        line("container.list", json!({}), json!([{"ok": {"containers": []}}]), true),
        line("image.list", json!({}), json!([{"ok": {"images": all.images}}]), true),
        line("volume.list", json!({}), json!([{"ok": {"volumes": []}}]), true),
        line("disk.usage", json!({}), json!([{"ok": {"disk": {"images_bytes": 1, "containers_bytes": 0,
            "volumes_bytes": 0, "build_cache_bytes": 0, "logs_bytes": 0, "reclaimable_bytes": 0}}}]), true),
        line("disk.reclaim", json!({"dry_run": true}), json!([{"ok": gone(true)}]), true),
        line("disk.reclaim", json!({"dry_run": null}), json!([real]), false),
        line("events", json!({}), done.clone(), true),
        line("stats", json!({}), done, true),
    ]
    .join("\n");
    let run = std::env::temp_dir().join(format!("dzd-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&run);
    let fake = doze_containers_client::fake::FakeEngine::start(&run, &script).unwrap();
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(fake.socket().to_owned());
    let h = Hub::start(o);
    let start = std::time::Instant::now();
    while h.engine().reclaimable.is_none() {
        assert!(
            start.elapsed().as_secs() < 10,
            "the hub never read the engine"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    (fake, h)
}

/// The Images page's "Remove 2 images" (owner's report: it did nothing): the engine removes them with its VM
/// asleep and tells each image that went and the disk after it; the hub folds those, and the card goes. Nothing
/// wakes the VM for it, and nothing is read again: the lists are read once, on connecting.
#[cfg(unix)]
#[test]
fn a_clean_up_is_told_back_so_its_card_goes_and_wakes_nothing() {
    use crate::containers::clean;
    let went = serde_json::json!({"ok": {"reclaimed": {"dry_run": false, "bytes": 338u64 << 20, "images": [
        {"digest": format!("sha256:{}", "1".repeat(64)), "references": ["old/a:1"], "bytes": 169u64 << 20},
        {"digest": format!("sha256:{}", "2".repeat(64)), "references": ["old/b:1"], "bytes": 169u64 << 20},
    ]}}});
    let (fake, h) = cleaning_engine("ok", &went);
    let before = h.engine();
    assert_eq!(before.images.len(), day().images.len());
    assert_eq!(
        clean::card(before.clean_up().as_ref(), false)
            .unwrap()
            .label,
        "Remove 2 images"
    );
    let answer = h.engine_clean();
    assert_eq!(clean::said(&answer), "Removed 2 images, 338 MB");
    // What the engine tells after it: the images that went, and the disk with nothing left to clean.
    let mut told = before.images.iter().map(|i| {
        serde_json::json!({"event": {"event": "image-removed", "seq": 9, "at_ms": 1, "digest": i.digest}})
    });
    let start = std::time::Instant::now();
    while fake.open("events") == 0 {
        assert!(start.elapsed().as_secs() < 10, "no events stream");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for e in told.by_ref() {
        assert_eq!(fake.push("events", &e), 1);
    }
    let disk = serde_json::json!({"event": {"event": "disk", "seq": 10, "at_ms": 1,
        "disk": before.disk.unwrap(), "reclaimable": {"dry_run": true, "images": [], "bytes": 0}}});
    assert_eq!(fake.push("events", &disk), 1);
    while !h.engine().images.is_empty() || h.engine().clean_up().is_some_and(|c| c.bytes > 0) {
        assert!(
            start.elapsed().as_secs() < 10,
            "the hub never folded what the engine told"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        clean::card(h.engine().clean_up().as_ref(), false),
        None,
        "the card goes"
    );
    let ops = fake.ops();
    assert!(!ops.iter().any(|o| o == "engine.wake"), "{ops:?}");
    for read_once in ["image.list", "volume.list", "disk.usage", "container.list"] {
        assert_eq!(
            ops.iter().filter(|o| *o == read_once).count(),
            1,
            "{read_once}: {ops:?}"
        );
    }
    let real = fake
        .seen()
        .into_iter()
        .filter(|l| {
            l.contains(r#""op":"disk.reclaim""#) && !l.contains("dry_run") && !l.contains("volumes")
        })
        .count();
    assert_eq!(real, 1, "one clean-up asked, volumes kept");
}

/// A clean-up the engine refuses says why, and the card stays as it was.
#[cfg(unix)]
#[test]
fn a_refused_clean_up_says_why_and_the_card_stays() {
    use crate::containers::clean;
    let refused =
        serde_json::json!({"err": {"code": "internal", "message": "the blob store is read-only"}});
    let (_fake, h) = cleaning_engine("no", &refused);
    let answer = h.engine_clean();
    assert_eq!(
        clean::said(&answer),
        "Nothing was removed: the blob store is read-only"
    );
    let after = h.engine();
    assert_eq!(after.images.len(), day().images.len());
    assert_eq!(
        clean::card(after.clean_up().as_ref(), false).unwrap().label,
        "Remove 2 images"
    );
}
