//! Docker's merge of image and request, as a table of `docker run ...` lines and what ends up running.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::time::Duration;

use doze_oci::ImageConfig;
use doze_runspec::{
    ContainerRequest, DEFAULT_PATH, HealthOverride, Host, NetworkMode, ProcessSpec, resolve,
};

fn image(name: &str) -> ImageConfig {
    let config = match name {
        "alpine" => {
            r#"{"Env":["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"],"Cmd":["/bin/sh"]}"#
        }
        "nginx" => {
            r#"{"Env":["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin","NGINX_VERSION=1.27.0"],
            "Entrypoint":["/docker-entrypoint.sh"],"Cmd":["nginx","-g","daemon off;"],"StopSignal":"SIGQUIT",
            "ExposedPorts":{"80/tcp":{}},"Labels":{"maintainer":"NGINX","tier":"web"}}"#
        }
        "postgres" => {
            r#"{"Env":["PGDATA=/var/lib/postgresql/data"],"Entrypoint":["docker-entrypoint.sh"],"Cmd":["postgres"],
            "Volumes":{"/var/lib/postgresql/data":{}},"User":"postgres","WorkingDir":"/var/lib/postgresql/",
            "Healthcheck":{"Test":["CMD-SHELL","pg_isready"],"Interval":5000000000,"Retries":10}}"#
        }
        "shellform" => r#"{"Cmd":["/bin/sh","-c","echo hi"],"Env":null,"Labels":null}"#,
        "entryonly" => r#"{"Entrypoint":["/app"]}"#,
        "empty" => "{}",
        other => panic!("no image {other}"),
    };
    let json = format!(r#"{{"architecture":"arm64","os":"linux","config":{config}}}"#);
    ImageConfig::parse(json.as_bytes()).unwrap()
}

/// Reads the part of `docker run`'s command line that these tests use, the way the client fills its request.
fn docker_run(line: &str) -> (ImageConfig, ContainerRequest) {
    let mut words = line.split_whitespace().skip(2).map(str::to_owned);
    let mut request = ContainerRequest::default();
    let next = |words: &mut dyn Iterator<Item = String>| words.next().unwrap();
    let image = loop {
        let word = next(&mut words);
        match word.as_str() {
            "--entrypoint" => {
                let value = next(&mut words);
                request.entrypoint = Some(vec![if value == "''" { String::new() } else { value }]);
            }
            "-e" => request.env.push(next(&mut words)),
            "-t" => request.tty = true,
            "-w" => request.working_dir = Some(next(&mut words)),
            "-u" => request.user = Some(next(&mut words)),
            "-h" => request.hostname = Some(next(&mut words)),
            "--stop-signal" => request.stop_signal = Some(next(&mut words)),
            "--net" => request.network_mode = NetworkMode::parse(&next(&mut words)),
            "-l" => {
                let label = next(&mut words);
                let (key, value) = label.split_once('=').unwrap();
                request.labels.insert(key.to_owned(), value.to_owned());
            }
            name => break image(name),
        }
    };
    let command: Vec<String> = words.collect();
    if !command.is_empty() {
        request.command = Some(command);
    }
    (image, request)
}

fn host() -> Host {
    Host {
        container_id: "0123456789abcdef0123456789abcdef".to_owned(),
        client_env: BTreeMap::from([("TOKEN".to_owned(), "from-client".to_owned())]),
        hostname: "laptop".to_owned(),
    }
}

fn run(line: &str) -> ProcessSpec {
    let (image, request) = docker_run(line);
    resolve(&image, &request, &host()).unwrap()
}

fn fails(line: &str) -> String {
    let (image, request) = docker_run(line);
    resolve(&image, &request, &host()).unwrap_err().to_string()
}

#[test]
fn argv_table() {
    let cases: &[(&str, &[&str])] = &[
        ("docker run alpine", &["/bin/sh"]),
        ("docker run alpine echo hi", &["echo", "hi"]),
        (
            "docker run nginx",
            &["/docker-entrypoint.sh", "nginx", "-g", "daemon off;"],
        ),
        (
            "docker run nginx nginx-debug",
            &["/docker-entrypoint.sh", "nginx-debug"],
        ),
        ("docker run --entrypoint /bin/sh nginx", &["/bin/sh"]),
        (
            "docker run --entrypoint /bin/sh nginx -c true",
            &["/bin/sh", "-c", "true"],
        ),
        ("docker run --entrypoint '' nginx ls /", &["ls", "/"]),
        ("docker run shellform", &["/bin/sh", "-c", "echo hi"]),
        ("docker run shellform ls", &["ls"]),
        ("docker run entryonly", &["/app"]),
        ("docker run entryonly --flag", &["/app", "--flag"]),
        ("docker run --entrypoint /other entryonly", &["/other"]),
        ("docker run empty true", &["true"]),
        ("docker run --entrypoint /bin/true empty", &["/bin/true"]),
    ];
    for (line, want) in cases {
        assert_eq!(run(line).argv, *want, "{line}");
    }
}

#[test]
fn no_command_is_an_error_in_dockers_words() {
    for line in [
        "docker run empty",
        "docker run --entrypoint '' nginx",
        "docker run --entrypoint '' alpine",
    ] {
        assert_eq!(fails(line), "no command specified", "{line}");
    }
}

#[test]
fn an_empty_entrypoint_list_keeps_the_image_cmd() {
    let request = ContainerRequest {
        entrypoint: Some(Vec::new()),
        ..ContainerRequest::default()
    };
    let spec = resolve(&image("nginx"), &request, &host()).unwrap();
    assert_eq!(spec.argv, ["nginx", "-g", "daemon off;"]);
    let request = ContainerRequest {
        command: Some(Vec::new()),
        ..ContainerRequest::default()
    };
    assert_eq!(
        resolve(&image("alpine"), &request, &host()).unwrap().argv,
        ["/bin/sh"]
    );
}

#[test]
fn env_table() {
    let path = format!("PATH={DEFAULT_PATH}");
    let cases: &[(&str, &[&str])] = &[
        ("docker run alpine", &[&path, "HOSTNAME=0123456789ab"]),
        ("docker run empty true", &[&path, "HOSTNAME=0123456789ab"]),
        (
            "docker run -t alpine",
            &[&path, "HOSTNAME=0123456789ab", "TERM=xterm"],
        ),
        ("docker run -h web alpine", &[&path, "HOSTNAME=web"]),
        ("docker run --net host alpine", &[&path, "HOSTNAME=laptop"]),
        (
            "docker run -e A=1 nginx",
            &[
                &path,
                "HOSTNAME=0123456789ab",
                "A=1",
                "NGINX_VERSION=1.27.0",
            ],
        ),
        (
            "docker run -e NGINX_VERSION=9 nginx",
            &[&path, "HOSTNAME=0123456789ab", "NGINX_VERSION=9"],
        ),
        (
            "docker run -e PATH=/x alpine",
            &["PATH=/x", "HOSTNAME=0123456789ab"],
        ),
        (
            "docker run -e A=1 -e A=2 alpine",
            &[&path, "HOSTNAME=0123456789ab", "A=2"],
        ),
        (
            "docker run -e TOKEN alpine",
            &[&path, "HOSTNAME=0123456789ab", "TOKEN=from-client"],
        ),
        (
            "docker run -e MISSING alpine",
            &[&path, "HOSTNAME=0123456789ab"],
        ),
        (
            "docker run -e NGINX_VERSION nginx",
            &[&path, "HOSTNAME=0123456789ab"],
        ),
        (
            "docker run -t -e TERM=dumb alpine",
            &[&path, "HOSTNAME=0123456789ab", "TERM=dumb"],
        ),
        (
            "docker run -e A=b=c -e EMPTY= alpine",
            &[&path, "HOSTNAME=0123456789ab", "A=b=c", "EMPTY="],
        ),
    ];
    for (line, want) in cases {
        assert_eq!(run(line).env, *want, "{line}");
    }
    assert_eq!(
        fails("docker run -e =x alpine"),
        "invalid environment variable: =x"
    );
}

#[test]
fn working_dir_user_signal_and_labels() {
    let spec = run("docker run alpine");
    assert_eq!((spec.working_dir.as_str(), spec.user.as_str()), ("/", ""));
    assert_eq!(spec.stop_signal.name(), "SIGTERM");
    assert_eq!(spec.stop_timeout, Some(Duration::from_secs(10)));
    assert_eq!(spec.hostname, "0123456789ab");

    let spec = run("docker run postgres");
    assert_eq!(
        (spec.working_dir.as_str(), spec.user.as_str()),
        ("/var/lib/postgresql", "postgres")
    );
    assert_eq!(spec.image_volumes, ["/var/lib/postgresql/data"]);
    let spec = run("docker run -w /tmp/x/ -u 1000:1000 postgres");
    assert_eq!(
        (spec.working_dir.as_str(), spec.user.as_str()),
        ("/tmp/x", "1000:1000")
    );
    assert_eq!(
        fails("docker run -w tmp alpine"),
        "the working directory 'tmp' is invalid, it needs to be an absolute path"
    );

    assert_eq!(run("docker run nginx").stop_signal.number(), 3);
    assert_eq!(
        run("docker run --stop-signal 9 nginx").stop_signal.name(),
        "SIGKILL"
    );
    assert_eq!(
        run("docker run --stop-signal rtmin+3 alpine")
            .stop_signal
            .number(),
        37
    );
    assert_eq!(
        fails("docker run --stop-signal SIGNOPE alpine"),
        "invalid signal: SIGNOPE"
    );

    let labels = run("docker run -l tier=db -l mine=yes nginx").labels;
    let pairs: Vec<_> = labels
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [("maintainer", "NGINX"), ("mine", "yes"), ("tier", "db")]
    );
}

#[test]
fn exposed_ports_are_a_union() {
    let (image, mut request) = docker_run("docker run nginx");
    request.expose = vec!["9000".to_owned(), "53/udp".to_owned()];
    request.ports = doze_runspec::parse_port_spec("8443:443").unwrap();
    let spec = resolve(&image, &request, &host()).unwrap();
    let ports: Vec<&str> = spec.exposed_ports.iter().map(String::as_str).collect();
    assert_eq!(ports, ["443/tcp", "53/udp", "80/tcp", "9000/tcp"]);
}

#[test]
fn healthcheck_from_the_image_and_over_it() {
    let health = run("docker run postgres").health.unwrap();
    assert_eq!(health.argv, ["/bin/sh", "-c", "pg_isready"]);
    assert_eq!(health.interval, Duration::from_secs(5));
    assert_eq!(health.timeout, Duration::from_secs(30));
    assert_eq!(health.retries, 10);
    assert!(run("docker run alpine").health.is_none());

    let (image, mut request) = docker_run("docker run postgres");
    request.healthcheck = Some(HealthOverride {
        test: vec!["NONE".to_owned()],
        ..HealthOverride::default()
    });
    assert!(resolve(&image, &request, &host()).unwrap().health.is_none());
    request.healthcheck = Some(HealthOverride {
        test: vec!["CMD".to_owned(), "true".to_owned()],
        retries: 1,
        ..HealthOverride::default()
    });
    let health = resolve(&image, &request, &host()).unwrap().health.unwrap();
    assert_eq!(
        (health.argv.as_slice(), health.retries),
        (["true".to_owned()].as_slice(), 1)
    );
    assert_eq!(health.interval, Duration::from_secs(5));
}

#[test]
fn request_checks() {
    let base = || docker_run("docker run alpine");
    let err = |request: &ContainerRequest| {
        resolve(&base().0, request, &host())
            .unwrap_err()
            .to_string()
    };

    let mut request = base().1;
    request
        .sysctls
        .insert("vm.max_map_count".to_owned(), "262144".to_owned());
    assert_eq!(
        err(&request),
        "sysctl \"vm.max_map_count\" is not in a separate kernel namespace"
    );

    let mut request = base().1;
    request
        .sysctls
        .insert("net.core.somaxconn".to_owned(), "1024".to_owned());
    assert!(resolve(&base().0, &request, &host()).is_ok());
    request.network_mode = NetworkMode::Host;
    assert_eq!(
        err(&request),
        "sysctl \"net.core.somaxconn\" not allowed in host network namespace"
    );

    let mut request = base().1;
    request.resources.oom_score_adj = 1001;
    assert_eq!(
        err(&request),
        "Invalid value 1001, range for oom score adj is [-1000, 1000]"
    );

    let mut request = base().1;
    request.network_mode = NetworkMode::parse("container:db");
    request.hostname = Some("x".to_owned());
    assert_eq!(
        err(&request),
        "conflicting options: hostname and the network mode"
    );
    request.hostname = None;
    request.ports = doze_runspec::parse_port_spec("80").unwrap();
    assert_eq!(
        err(&request),
        "conflicting options: port publishing and the container type network mode"
    );

    let mut request = base().1;
    request.platform = Some("linux/amd64".parse().unwrap());
    assert_eq!(
        err(&request),
        "image was found but does not match the specified platform: wanted linux/amd64, actual: linux/arm64"
    );
    request.platform = Some("linux/arm64/v8".parse().unwrap());
    assert!(resolve(&base().0, &request, &host()).is_ok());

    let mut request = base().1;
    request.security_opts = vec![
        "apparmor=unconfined".to_owned(),
        "no-new-privileges".to_owned(),
    ];
    request.stop_timeout = Some(-1);
    let spec = resolve(&base().0, &request, &host()).unwrap();
    assert!(spec.security.no_new_privileges);
    assert_eq!(spec.notes.len(), 1);
    assert_eq!(spec.stop_timeout, None);
}
