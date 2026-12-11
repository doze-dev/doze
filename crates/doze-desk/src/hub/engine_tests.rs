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
    h.engine_hint();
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
            container: "web".into()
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
    let said = not_followed(&known, ("post", "mail"), StackVerb::Sleep, |_| {
        Some(awake.clone())
    });
    assert_eq!(
        said.as_deref(),
        Some(
            "post-mail is still awake: its stack post said it was done, but the containers engine still runs it. \
             In post's folder: doze wake mail && doze sleep mail"
        )
    );
    assert!(
        not_followed(&known, ("post", "mail"), StackVerb::Off, |_| Some(
            awake.clone()
        ))
        .is_some()
    );
    assert_eq!(
        not_followed(&known, ("post", "mail"), StackVerb::Sleep, |_| Some(
            asleep.clone()
        )),
        None
    );
    assert_eq!(
        not_followed(&known, ("post", "mail"), StackVerb::Sleep, |_| None),
        None
    );
    assert_eq!(
        not_followed(&known, ("post", "push"), StackVerb::Sleep, |_| Some(
            awake.clone()
        )),
        None
    );
    assert_eq!(
        not_followed(&known, ("shop", "mail"), StackVerb::Sleep, |_| Some(
            awake.clone()
        )),
        None
    );
}
