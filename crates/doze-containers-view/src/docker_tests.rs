use super::*;

pub(crate) fn docker() -> Docker {
    Docker {
        host: "unix:///Users/you/.doze/containers/run/docker.sock".into(),
        context: ContextState::Absent,
        default_socket: DefaultSocket {
            path: DEFAULT_SOCKET.into(),
            holder: Holder::None,
            target: None,
            live: false,
        },
        cli: Some("/opt/homebrew/bin/docker".into()),
        cli_version: None,
        install_cli: None,
        env_host: None,
        current_context: None,
    }
}

#[test]
fn each_system_gets_its_own_install_line() {
    assert_eq!(install_hint(Os::Mac, None), "brew install docker");
    let ubuntu = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";
    assert_eq!(
        install_hint(Os::Linux, Some(ubuntu)),
        "sudo apt install docker-cli"
    );
    assert_eq!(
        install_hint(Os::Linux, Some("NAME=\"Fedora Linux\"\nID=fedora\n")),
        "sudo dnf install docker-cli"
    );
    let rocky = "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n";
    assert_eq!(
        install_hint(Os::Linux, Some(rocky)),
        "sudo dnf install docker-cli"
    );
    assert!(install_hint(Os::Linux, None).contains("docker-cli"));
}

#[test]
fn a_link_names_its_holder_by_where_it_points() {
    for (target, holder) in [
        ("/Users/me/.docker/run/docker.sock", Holder::DockerDesktop),
        ("/Users/me/.orbstack/run/docker.sock", Holder::OrbStack),
        ("/Users/me/.colima/default/docker.sock", Holder::Colima),
        ("/Users/me/.rd/docker.sock", Holder::RancherDesktop),
        ("/tmp/somewhere.sock", Holder::Unknown),
    ] {
        assert_eq!(Holder::by_target(target), holder, "{target}");
    }
    assert_eq!(Holder::DockerDesktop.word(), "docker-desktop");
    assert_eq!(ContextState::Stale.word(), "stale");
}

/// Boards cli-04 and cli-18: `status`'s docker line.
#[test]
fn the_status_line_says_how_docker_reaches_the_engine_and_who_has_the_default_socket() {
    let mut d = docker();
    assert_eq!(
        d.status_line(),
        "not pointed here yet · default socket free"
    );
    d.env_host = Some(d.host.clone());
    assert_eq!(d.pointed(), Pointed::Shell);
    assert_eq!(d.status_line(), "this shell → doze · default socket free");
    d.env_host = None;
    d.default_socket.holder = Holder::Doze;
    assert_eq!(d.status_line(), "default socket → doze");
    d.default_socket.holder = Holder::DockerDesktop;
    d.cli = None;
    assert_eq!(
        d.status_line(),
        "default socket held by Docker Desktop · no docker on PATH"
    );
    // A DOCKER_HOST that names another engine is not here, whatever the context says.
    d.env_host = Some("unix:///var/run/docker.sock".into());
    d.current_context = Some("doze".into());
    d.context = ContextState::Present;
    assert_eq!(d.pointed(), Pointed::No);
    d.env_host = None;
    assert_eq!(d.pointed(), Pointed::Context);
}

/// Board cli-01, as of the owner's call (2026-12-09): under an empty list, a container to run with this program
/// alone, and one quiet line that a docker CLI here works too; nothing about docker when there is none, or when it
/// already points here.
#[test]
fn an_empty_list_says_what_to_run_and_that_docker_works_too() {
    let d = docker();
    assert_eq!(
        d.first_line(),
        "/opt/homebrew/bin/docker · not pointed here yet"
    );
    let next: Vec<String> = d
        .first_steps(Os::Mac, &Invocation::dzc())
        .iter()
        .map(Line::plain)
        .collect();
    assert_eq!(
        next,
        [
            "Next: dzc run --rm -p 8080:80 nginx",
            "      Docker's CLI works too: eval \"$(dzc shell-init)\"",
        ]
    );
    let mut pointed = docker();
    pointed.default_socket.holder = Holder::Doze;
    assert_eq!(
        pointed.first_steps(Os::Linux, &Invocation::doze()).len(),
        1,
        "pointed already: nothing to say of docker"
    );
    let mut none = docker();
    none.cli = None;
    none.install_cli = Some("brew install docker".into());
    assert_eq!(
        none.first_steps(Os::Mac, &Invocation::doze())
            .iter()
            .map(Line::plain)
            .collect::<Vec<_>>(),
        ["Next: doze containers run --rm -p 8080:80 nginx"]
    );
}

/// Board cli-03: the env line and the shell line, for each shell.
#[test]
fn env_and_shell_init_print_the_address_for_each_shell() {
    let host = "unix:///Users/you/.doze/containers/run/docker.sock";
    assert_eq!(env_text(host, false), format!("DOCKER_HOST={host}\n"));
    assert_eq!(env_text(host, true), format!("{host}\n"));
    assert_eq!(
        shell_init(Shell::Zsh, host),
        format!("export DOCKER_HOST='{host}'\nunset DOCKER_CONTEXT\n")
    );
    assert_eq!(
        shell_init(Shell::Fish, host),
        format!("set -gx DOCKER_HOST '{host}'\nset -e DOCKER_CONTEXT\n")
    );
    assert_eq!(
        shell_init(Shell::Sh, "unix:///it's/x"),
        "export DOCKER_HOST='unix:///it'\\''s/x'\nunset DOCKER_CONTEXT\n"
    );
    assert_eq!(Shell::of(Some("/opt/homebrew/bin/fish")), Shell::Fish);
    assert_eq!(Shell::of(Some("/bin/dash")), Shell::Sh);
    assert_eq!(Shell::of(None), Shell::Sh);
}

#[test]
fn dockers_version_is_cut_to_two_parts() {
    assert_eq!(
        cli_version("Docker version 29.1.3, build abc123").as_deref(),
        Some("29.1")
    );
    assert_eq!(cli_version("nonsense"), None);
}
