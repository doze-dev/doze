#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::docker::tests::docker;

fn engine(vm: VmPhase, running: u32) -> EngineView {
    EngineView {
        seq: None,
        vm,
        step: None,
        problem: None,
        footprint_bytes: 0,
        running,
        sleeps_at_ms: None,
        version: "0.1.0".into(),
        wakes_in_ms: None,
        warm_bytes: None,
        last_reclaim: None,
        since_ms: None,
        last_wake: None,
        needs_you: Vec::new(),
        daemon_bytes: None,
        connect_wakes_in_ms: None,
        warm_secs: None,
        slept_because: None,
    }
}

/// Board cli-10: the rows as drawn, the second lines under their details, and the verdict.
#[test]
fn doctor_draws_its_rows_and_says_how_many_passed() {
    let inv = Invocation::DZC;
    let e = engine(VmPhase::Awake, 2);
    let mut d = docker();
    d.cli_version = Some("29.1".into());
    d.default_socket.holder = Holder::DockerDesktop;
    d.default_socket.live = true;
    d.env_host = Some(d.host.clone());
    let checks = vec![
        engine_row(
            Ok(&e),
            "/Users/you/.doze/containers/run/engine.sock",
            Some("/Users/you"),
            crate::Os::Mac,
            &inv,
        ),
        host_row(
            "program",
            Some("yes"),
            true,
            "doze-containerd 0.1.0, files match the manifest",
        ),
        socket_path(72, 103),
        docker_row(&d),
        default_socket(&d, &inv),
        pull("busybox:1.37", Ok(1300)),
        name_lookup("registry-1.docker.io", Ok(0)),
        published_port(
            Some(5432),
            Err("pid 812 (postgres) holds it · stop that, or publish another port"),
        ),
    ];
    let said: Vec<String> = lines(&checks).iter().map(Line::plain).collect();
    assert_eq!(
        said,
        [
            "✓  engine          answers at ~/.doze/containers/run/engine.sock · awake · 2 running",
            "✓  program         doze-containerd 0.1.0, files match the manifest",
            "✓  socket path     72 characters (the limit is 103)",
            "✓  docker          /opt/homebrew/bin/docker 29.1 → doze (this shell)",
            "!  default socket  /var/run/docker.sock belongs to Docker Desktop",
            "                   tools that ignore DOCKER_HOST still talk to it · dzc default",
            "✓  pull            busybox:1.37 from Docker Hub in 1.3 s",
            "✓  name lookup     a container resolved registry-1.docker.io",
            "✗  published port  127.0.0.1:5432 did not answer",
            "                   pid 812 (postgres) holds it · stop that, or publish another port",
        ]
    );
    let (line, problem) = verdict(&checks);
    assert_eq!(
        line.unwrap().plain(),
        "Partial: 6 of 8 checks passed. Exit 1"
    );
    assert_eq!(problem.unwrap().code.exit, 1);
}

/// Board docker-05: the quick checks do not wake the engine; asleep is a pass, and a free default socket a hint.
#[test]
fn the_quick_rows_pass_with_the_engine_asleep() {
    let inv = Invocation::DZC;
    let e = engine(VmPhase::Asleep, 0);
    let row = engine_row(Ok(&e), "/run/x/engine.sock", None, crate::Os::Linux, &inv);
    assert_eq!(
        (row.state, row.detail.as_str()),
        (State::Ok, "answers at /run/x/engine.sock · asleep")
    );
    let d = docker();
    let free = default_socket(&d, &inv);
    assert_eq!(
        (
            free.state,
            free.detail.as_str(),
            free.more.as_deref(),
            free.fix.as_deref()
        ),
        (
            State::Warn,
            "/var/run/docker.sock is free",
            Some("IDEs and test libraries look there · dzc default"),
            Some("dzc default")
        )
    );
    assert_eq!(
        docker_row(&d).detail,
        "/opt/homebrew/bin/docker · not pointed here yet"
    );
    assert_eq!(verdict(&[row, free]), (None, None));
    assert_eq!(context(&d, &inv), None);
}

#[test]
fn what_is_missing_says_its_fix() {
    let inv = Invocation::DOZE;
    let down = crate::problem::engine_down(
        "/x/engine.sock",
        &crate::problem::Down::Missing,
        crate::Os::Linux,
        &crate::problem::start_engine(crate::Os::Linux, None, "/h", &inv),
        true,
    );
    let row = engine_row(Err(&down), "/x/engine.sock", None, crate::Os::Linux, &inv);
    assert_eq!(
        row.state,
        State::Warn,
        "no engine is a warning: it is installed separately"
    );
    assert_eq!(row.fix.as_deref(), Some("doze containers install"));
    assert_eq!(
        row.whole(),
        "containers need doze's engine, which isn't installed yet: doze containers install"
    );
    let mut d = docker();
    d.cli = None;
    d.install_cli = Some("brew install docker".into());
    let row = docker_row(&d);
    assert_eq!(
        (row.state, row.detail.as_str(), row.fix.as_deref()),
        (
            State::Warn,
            "no docker on your PATH (Doze brings none)",
            Some("brew install docker")
        )
    );
    d.context = ContextState::Stale;
    assert_eq!(
        context(&d, &inv).unwrap().fix.as_deref(),
        Some("doze containers context")
    );
    assert_eq!(
        program_missing(crate::Os::Linux, &inv).fix.as_deref(),
        Some("doze containers install")
    );
    let mac = program_missing(crate::Os::Mac, &inv);
    assert_eq!(mac.fix, None, "a Mac's install has nothing to install");
    assert!(mac.whole().contains("Homebrew, the tarball"));
    let refused = crate::problem::other_protocol("another protocol", &inv);
    let row = engine_row(Err(&refused), "/x/engine.sock", None, crate::Os::Mac, &inv);
    assert_eq!(
        (row.state, row.fix.as_deref()),
        (State::Fail, Some("doze containers install"))
    );
    assert_eq!(socket_path(120, 103).state, State::Fail);
    assert_eq!(host_row("kvm", Some("no"), false, "x").state, State::Warn);
    assert_eq!(host_row("kvm", Some("no"), true, "x").state, State::Fail);
    assert_eq!(host_row("kvm", None, true, "x").state, State::NotChecked);
}

#[test]
fn the_real_tests_say_what_failed() {
    assert_eq!(
        pull("busybox:1.37", Err("registry unreachable")).whole(),
        "could not pull busybox:1.37: registry unreachable"
    );
    let lookup = name_lookup("registry-1.docker.io", Ok(1));
    assert_eq!(lookup.state, State::Fail);
    assert!(lookup.whole().contains("nslookup exited 1"));
    assert_eq!(
        published_port(Some(49152), Ok(210)).detail,
        "127.0.0.1:49152 reached a container in 210 ms"
    );
    // Audit 2026-12-09: a fast answer read "in 0.0 s".
    assert_eq!(
        published_port(Some(49152), Ok(21)).detail,
        "127.0.0.1:49152 reached a container in 21 ms"
    );
    assert_eq!(wake_failed("no hypervisor").state, State::Fail);
    // A check that could not be made is a note, exit 11.
    let (line, problem) = verdict(&[host_unanswered("/x/doze-containerd")]);
    assert!(line.is_none());
    let p = problem.unwrap();
    assert_eq!(
        (p.code.exit, p.message.as_str()),
        (11, "0 of 1 checked; 1 could not be (marked ·)")
    );
}
