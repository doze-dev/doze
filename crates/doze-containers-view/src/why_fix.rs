//! The fixes of [`crate::why`]: each as the line to copy where the container is made (a `docker run`, its service
//! in `compose.yaml`, its block in `doze.hcl`), then the step that makes it again with the change. Nothing here
//! changes a container: its environment, ports and platform are fixed when it is made.

use crate::why::{Cause, Facts, Fix, Why, is_alternative, plain, titled};
use crate::why_read::{Found, Read};
use doze_containers_proto::control::{ContainerView, NeedsYouView};
use doze_runspec::{HostPort, Mount};

/// Where a container was made, so a fix is written in that place's words.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Made {
    /// `docker run` (or any other client).
    Run,
    /// A Compose service, and the folder its project is in.
    Compose {
        service: String,
        dir: Option<String>,
    },
    /// A doze stack's `container` block.
    Stack { block: String },
}

fn made(c: &ContainerView) -> Made {
    let labels = &c.request.labels;
    if let Some(service) = labels.get(crate::page::COMPOSE_SERVICE) {
        return Made::Compose {
            service: service.clone(),
            dir: labels.get(crate::home::COMPOSE_DIR).cloned(),
        };
    }
    match crate::verbs::stack_of(c) {
        Some((_, block)) => Made::Stack { block },
        None => Made::Run,
    }
}

/// One setting written where `c` is made: a variable (`env`), a published port (`port`), a platform.
enum Setting<'a> {
    Env(&'a str, &'a str),
    Port(u16, u16),
    Platform(&'a str),
    Memory(&'a str),
}

/// The line that sets `s` where `c` is made, and where it goes; `None` where that place has no word for it.
fn line(c: &ContainerView, s: &Setting<'_>) -> Option<(String, String)> {
    let m = made(c);
    let (place, text) = match (&m, s) {
        (Made::Run, Setting::Env(k, v)) => ("docker run".to_owned(), format!("-e {k}={v}")),
        (Made::Run, Setting::Port(h, p)) => ("docker run".to_owned(), format!("-p {h}:{p}")),
        (Made::Run, Setting::Platform(a)) => {
            ("docker run".to_owned(), format!("--platform linux/{a}"))
        }
        (Made::Run, Setting::Memory(b)) => ("docker run".to_owned(), format!("--memory {b}")),
        (Made::Compose { service, .. }, s) => {
            let (key, text) = match s {
                Setting::Env(k, v) => ("environment", format!("{k}: {v}").trim_end().to_owned()),
                Setting::Port(h, p) => ("ports", format!("- \"{h}:{p}\"")),
                Setting::Platform(a) => ("platform", format!("platform: linux/{a}")),
                Setting::Memory(b) => ("mem_limit", format!("mem_limit: {b}")),
            };
            (
                format!("services › {service} › {key} in compose.yaml"),
                text,
            )
        }
        (Made::Stack { block }, s) => {
            let text = match s {
                Setting::Env(k, v) => format!("env = {{ {k} = \"{v}\" }}"),
                Setting::Port(h, _) => format!("host_port = {h}"),
                Setting::Platform(a) => format!("platform = \"linux/{a}\""),
                Setting::Memory(_) => return None,
            };
            (format!("container \"{block}\" in doze.hcl"), text)
        }
    };
    Some((place, text))
}

fn fix(c: &ContainerView, says: impl Fn(&str) -> String, s: &Setting<'_>) -> Option<Fix> {
    line(c, s).map(|(place, line)| Fix {
        says: says(&place),
        line,
    })
}

/// The step after a fix: how the container is made again with it.
fn remade(c: &ContainerView) -> String {
    match made(c) {
        Made::Run => "A container keeps what it was made with: remove this one and run it again with the change."
            .to_owned(),
        Made::Compose { dir, .. } => format!(
            "Then run docker compose up -d{}: Compose makes it again with the change.",
            dir.map(|d| format!(" in {d}")).unwrap_or_default()
        ),
        Made::Stack { .. } => "Then run doze up: doze makes it again with the change.".to_owned(),
    }
}

/// A cause read from its log, with its fixes.
pub(crate) fn said(c: &ContainerView, found: Found, f: &Facts<'_>) -> Why {
    let (cause, title, short) = titled(c, &found);
    let mut w = plain(cause.clone(), title, found.quote.clone(), "from its log");
    w.short = short;
    match (&cause, &found.read) {
        (Cause::Password { var, app }, Read::Password(vars)) => password(c, &mut w, var, app, vars),
        (Cause::Env(var), _) => {
            w.fixes.extend(fix(
                c,
                |p| format!("Add it, with its value, in {p}"),
                &Setting::Env(var, ""),
            ));
            w.then = Some(remade(c));
        }
        (Cause::PortInUse { port, .. }, _) => {
            let p = port.map_or_else(|| "the port".to_owned(), |p| format!("port {p}"));
            w.then = Some(format!(
                "Something else in its network already listens on {p}. If it shares a network (--network host, or \
                 another container's), stop what holds {p} there, or change the port it listens on."
            ));
        }
        (Cause::WrongCpu, _) => wrong_cpu(c, &mut w, f),
        (Cause::Denied, Read::Denied { path, exec }) => {
            denied(c, &mut w, path.as_deref(), *exec, f.os.this_machine())
        }
        (Cause::NotFound, Read::NotFound { what, exec }) => {
            not_found(c, &mut w, what.as_deref(), *exec)
        }
        _ => {}
    }
    w
}

/// The value a fix sets a database's password to: the example in the image's own words (Postgres's message says
/// `-e POSTGRES_PASSWORD=password`; MySQL's and MariaDB's pages use `my-secret-pw`). Pick your own.
fn example(app: &str) -> &'static str {
    if app == "Postgres" {
        "password"
    } else {
        "my-secret-pw"
    }
}

fn password(c: &ContainerView, w: &mut Why, var: &str, app: &str, vars: &[String]) {
    w.fixes.extend(fix(
        c,
        |p| format!("Set a password in {p}: this is the image's own example, so pick your own"),
        &Setting::Env(var, example(app)),
    ));
    for alt in vars.iter().filter(|v| is_alternative(v)) {
        // A value the entrypoint takes: it asks only that the variable is not empty.
        let (value, means) = if alt.contains("HOST_AUTH_METHOD") {
            (
                "trust",
                "no password at all (it says this is not recommended)",
            )
        } else if alt.contains("ALLOW_EMPTY") {
            ("yes", "root has no password, for local use only")
        } else if alt.contains("RANDOM") {
            (
                "yes",
                "it picks a password and prints it once in its log, after GENERATED ROOT PASSWORD",
            )
        } else {
            continue;
        };
        w.fixes.extend(fix(
            c,
            |_| format!("Or, as the image offers, {means}"),
            &Setting::Env(alt, value),
        ));
    }
    w.then = Some(remade(c));
}

fn wrong_cpu(c: &ContainerView, w: &mut Why, f: &Facts<'_>) {
    let arch = f.arch;
    let built = f
        .images
        .iter()
        .find(|i| i.references.contains(&c.image))
        .map(|i| i.platform.arch.clone())
        .filter(|a| a != arch);
    let here = f.os.this_machine();
    if matches!(made(c), Made::Run) {
        w.fixes.push(Fix {
            says: format!("Pull its build for {here}'s CPU, if the image has one"),
            line: format!("docker pull --platform linux/{arch} {}", c.image),
        });
    }
    w.fixes.extend(fix(
        c,
        |p| format!("And ask for it in {p}"),
        &Setting::Platform(arch),
    ));
    w.then = Some(match built {
        Some(b) => format!(
            "The image is built for linux/{b}. With no build for linux/{arch}, it has to be built for it."
        ),
        None => format!("With no build for linux/{arch}, the image has to be built for it."),
    });
}

/// The mount `path` is on, and the path under its source.
fn mount_of<'a>(c: &'a ContainerView, path: &str) -> Option<(&'a Mount, String)> {
    c.request
        .mounts
        .iter()
        .filter_map(|m| {
            let t = m.target().trim_end_matches('/');
            let rest = path.strip_prefix(t)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| (m, rest.to_owned()))
        })
        .max_by_key(|(m, _)| m.target().len())
}

fn denied(c: &ContainerView, w: &mut Why, path: Option<&str>, exec: bool, here: &str) {
    let user = c
        .request
        .user
        .clone()
        .unwrap_or_else(|| "the image's user".to_owned());
    let mount = path.and_then(|p| mount_of(c, p));
    match (path, mount) {
        (Some(p), Some((Mount::Bind { source, target, .. }, rest))) => {
            let on_host = format!("{}{rest}", source.trim_end_matches('/'));
            let (says, line) = if exec {
                (
                    format!("It comes from {on_host} on {here}: make it executable there"),
                    format!("chmod +x {on_host}"),
                )
            } else {
                (
                    format!("{target} is {source} on {here}. See who owns it"),
                    format!("ls -ldn {on_host}"),
                )
            };
            w.fixes.push(Fix { says, line });
            if !exec {
                w.then = Some(format!(
                    "Let the user it runs as ({user}) use {p}, or run it as the folder's owner (--user uid:gid)."
                ));
            }
        }
        (Some(p), Some((Mount::Volume { name, target, .. }, _))) => {
            let vol = name.as_deref().map_or_else(
                || "an unnamed volume".to_owned(),
                |n| format!("the volume {n}"),
            );
            w.then = Some(format!(
                "{target} is on {vol}. A volume first filled by another image or user can belong to someone else: \
                 {p} must be usable by {user}."
            ));
        }
        (Some(p), _) if exec => w.fixes.push(Fix {
            says: "Make it executable where the image is built (Dockerfile)".to_owned(),
            line: format!("RUN chmod +x {p}"),
        }),
        (Some(p), _) => {
            w.then = Some(format!(
                "Check that the user it runs as ({user}) may use {p}."
            ))
        }
        (None, _) => {
            w.then = Some(format!(
                "Check the files it uses, and the user it runs as ({user})."
            ))
        }
    }
}

fn not_found(c: &ContainerView, w: &mut Why, what: Option<&str>, exec: bool) {
    let r = &c.request;
    let given: Vec<&str> = r
        .entrypoint
        .iter()
        .chain(r.command.iter())
        .flatten()
        .map(String::as_str)
        .collect();
    let runs = if given.is_empty() {
        "the image's own command".to_owned()
    } else {
        given.join(" ")
    };
    let mut then = format!("It runs {runs}. Check the name, and that the image has it.");
    if exec && what.is_some_and(|w| w.ends_with(".sh")) {
        then.push_str(" A script saved with Windows line endings (CRLF) is not found either: save it with LF.");
    }
    w.then = Some(then);
}

/// The engine's `port-taken` notice: a program on this machine holds the published port.
pub(crate) fn host_port(c: &ContainerView, n: &NeedsYouView, f: &Facts<'_>) -> Why {
    let port: Option<u16> = n.details.get("port").and_then(|p| p.parse().ok());
    let holder = ["holder_container", "holder_name"]
        .iter()
        .find_map(|k| n.details.get(*k).filter(|h| !h.is_empty()))
        .cloned();
    let here = f.os.this_machine();
    let title = port.map_or_else(
        || format!("A port {} publishes is already in use on {here}", c.name),
        |p| format!("Port {p} is already in use on {here}"),
    );
    let quote = vec![n.fault.message.clone()];
    let mut w = plain(
        Cause::PortInUse { port, host: true },
        title,
        quote,
        "from the engine, when it tried to start it",
    );
    w.short = Some(port.map_or_else(
        || "a port is taken".to_owned(),
        |p| format!("port {p} is taken"),
    ));
    if let Some(p) = port {
        let inside = c
            .request
            .ports
            .iter()
            .find(|m| m.host_port == HostPort::Fixed(p))
            .map_or(p, |m| m.container_port);
        if let Some(alt) = p.checked_add(1) {
            w.fixes.extend(fix(
                c,
                |place| format!("Publish it on another port of {here}, such as {alt} ({place})"),
                &Setting::Port(alt, inside),
            ));
        }
    }
    let stop = holder.map(|h| format!("Or stop {h}, which has it now. "));
    w.then = Some(format!("{}{}", stop.unwrap_or_default(), remade(c)));
    w
}

/// A memory size as `--memory` and `mem_limit` take it: `512m`, `2g`.
pub(crate) fn memory_words(bytes: i64) -> String {
    const MIB: i64 = 1 << 20;
    const GIB: i64 = 1 << 30;
    if bytes >= GIB && bytes % GIB == 0 {
        format!("{}g", bytes / GIB)
    } else {
        format!("{}m", (bytes + MIB - 1) / MIB)
    }
}

/// Raise its memory limit to `more`, where it is made.
pub(crate) fn memory(c: &ContainerView, more: &str) -> Vec<Fix> {
    fix(
        c,
        |p| format!("Give it more, in {p}"),
        &Setting::Memory(more),
    )
    .into_iter()
    .collect()
}
