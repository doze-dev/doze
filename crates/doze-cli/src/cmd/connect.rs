//! `doze connect <name>` (new; the proposal's B6): an instance's own client, signed in, run on this
//! terminal. Everything about the client is the module's answer on the wire (`InstanceView.connect`: its program, the
//! arguments and variables with doze's address and the password filled in, its fallbacks), so the CLI knows no engine.
//! A container or a service that writes a `url` in doze.hcl has a client too, the one known for the URL's scheme, made
//! by the daemon the same way; for a scheme with no known client the address is said, for another client to use.
//!
//! The stack's daemon is started when it is not running (as `env` starts it), the instance is woken first (its
//! progress on stderr, as `up` shows it), then the client is looked for: in the engine's own build (`path`, once a
//! start has resolved it), else `program` on `PATH`, else each fallback on `PATH`. A container's is then looked for in the
//! container (`InstanceView.connect.inside`): its image most often has it, in the version that fits. The client runs with
//! Ctrl-C its own, and doze exits with its code (DZ0710), as `doze run` does. Its secrets stay in its variables, never its
//! arguments.

use crate::cli::args::Service;
use crate::cmd::ask::Asker;
use crate::cmd::nowhere;
use crate::cmd::progress::Boot;
use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::stack;
use crate::view::View;
use doze_containers_cli::{ClientInside, ClientRan, Io};
use doze_control::{ClientView, InsideView, InstanceView, Verb};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Service) -> Outcome {
    let name = a.name.clone();
    let (stack, _, conn) =
        crate::cmd::env::opened(ctx, mode, std::slice::from_ref(&name), "doze connect")?;
    let snap = nowhere::snapshot(ctx, &conn)?;
    let view = stack::declared(&snap)
        .find(|v| v.name == name)
        .ok_or_else(|| stack::not_declared(&snap, &name))?;
    nowhere::refuse(std::iter::once(view))?;
    if view.connect.is_none() {
        return Err(no_client(view));
    }
    // Woken first, so a slow first start (a download) is shown as it goes rather than as a client that hangs.
    let ask = Asker::unwatched(conn, &ctx.home, mode);
    let mut boot = Boot::begin(
        ctx.err,
        mode.err(),
        (stack.run_dir().log_file(), ctx.term.stderr),
        &name,
    );
    let woke = ask.verb_while(Verb::Wake, &name, &mut |image| boot.poll(ctx.err, image));
    boot.end(ctx.err);
    if let Err(stop) = woke {
        return Err(Report::new(mode).stopped(&name, &stop));
    }
    // Asked again: a start is what resolves the engine's build, and with it the client's place in it.
    let snap = stack::snapshot(&ask.conn)?;
    drop(ask);
    let view = stack::declared(&snap)
        .find(|v| v.name == name)
        .ok_or_else(|| stack::not_declared(&snap, &name))?;
    let Some(client) = view.connect.as_ref() else {
        return Err(no_client(view));
    };
    let path = ctx.host.var("PATH").unwrap_or_default();
    let pathext = ctx.host.var("PATHEXT");
    let here = find(
        client,
        OsStr::new(&path),
        pathext.as_deref().map(OsStr::new),
    );
    let Some(program) = here else {
        return match &client.inside {
            Some(inside) => in_the_container(ctx, mode, client, inside, view),
            None => Err(missing(client, view)),
        };
    };
    say(ctx, mode, client, &program, view);
    let env: Vec<(String, String)> = client.env.clone().into_iter().collect();
    let _ = ctx.out.flush();
    match ctx.host.run_env(&program, &client.args, &env) {
        Ok(code) => ended(&file_name(&program), &name, code),
        Err(e) => Err(Diagnostic::new(
            ids::COMMAND_UNRUNNABLE,
            format!("could not run {}: {e}", program.display()),
        )
        .fix(format!(
            "doze url {name} gives the address for another client"
        ))),
    }
}

/// How doze exits once the client has: with its code.
fn ended(program: &str, name: &str, code: u8) -> Outcome {
    match code {
        0 => Ok(Done::ok(View::Silent)),
        code => Err(Diagnostic::new(
            ids::command_exit(code),
            format!("{program} exited with status {code}"),
        )
        .fix(format!("doze logs {name} shows what the server said of it"))),
    }
}

/// None of the client's programs is here: the one in the container's image, run there.
fn in_the_container(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    c: &ClientView,
    inside: &InsideView,
    v: &InstanceView,
) -> Outcome {
    // There a client may be at a path of the image's, off its PATH (SQL Server's).
    let at = c.fallbacks.iter().map(String::as_str);
    let programs: Vec<&str> = programs(c)
        .chain(at.filter(|n| n.starts_with('/')))
        .collect();
    let what = ClientInside {
        container: &inside.container,
        programs: &programs,
        args: &inside.args,
        env: &inside.env,
    };
    let _ = ctx.out.flush();
    let mut ran = String::new();
    let mut found = |io: &mut Io<'_>, program: &str| {
        ran = file_name(Path::new(program));
        let _ = writeln!(
            io.err,
            "{} the container's own {ran} on {} · {} is not installed here",
            mode.err().dim("→"),
            v.name,
            c.program
        );
    };
    match crate::cmd::containers::client_inside(ctx, mode, &what, &mut found)? {
        ClientRan::Exited(code) => ended(&ran, &v.name, code),
        ClientRan::NoClient => Err(missing(c, v)),
    }
}

/// The names the client may have, the best first. One that is a path is none.
fn programs(c: &ClientView) -> impl Iterator<Item = &str> {
    std::iter::once(&c.program)
        .chain(&c.fallbacks)
        .map(String::as_str)
        .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))
}

/// The client to run: the engine's own build's, else `program`, else a fallback, on `path`. A name the module gives
/// is a program's name, never a path of its own.
pub(crate) fn find(c: &ClientView, path: &OsStr, pathext: Option<&OsStr>) -> Option<PathBuf> {
    // The daemon's own answer: an absolute path that can be run, else nothing of it.
    let own = Some(Path::new(&c.path))
        .filter(|p| p.is_absolute())
        .and_then(|p| doze_os::which::which_in(&c.path, OsStr::new(""), None).filter(|f| f == p));
    own.or_else(|| programs(c).find_map(|n| doze_os::which::which_in(n, path, pathext)))
}

/// "→ valkey-cli on cache (127.0.0.1:6390)", on stderr: stdout is the client's.
fn say(ctx: &mut Ctx<'_>, mode: &Mode, c: &ClientView, program: &Path, v: &InstanceView) {
    let name = file_name(program);
    let at = if v.endpoint.is_empty() {
        String::new()
    } else {
        format!(" ({})", v.endpoint)
    };
    let mut line = format!("{} {name} on {}{at}", mode.err().dim("→"), v.name);
    let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy());
    if stem.as_deref() != Some(c.program.as_str()) {
        line.push_str(&format!(" · {} is not installed here", c.program));
    }
    let _ = writeln!(ctx.err, "{line}");
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// An instance with no client: one disabled in doze.hcl (it has no address, whatever its block writes), a module that
/// declares none, an app, a container or a service ([`no_client_for_url`]).
fn no_client(v: &InstanceView) -> Diagnostic {
    if v.paused {
        let what = format!("{} {} is disabled in doze.hcl", v.kind, v.name);
        return Diagnostic::new(
            ids::NOTHING_TO_DO,
            format!("nothing to connect with: {what}"),
        )
        .fix("take enabled = false out of its block, then doze up".to_owned());
    }
    if matches!(v.kind.as_str(), "container" | "service") {
        return no_client_for_url(v);
    }
    let what = if v.kind == "module" {
        format!("the module that runs {} declares no client", v.name)
    } else {
        format!(
            "{} is {} {}: only a module's instance has a client",
            v.name,
            article(&v.kind),
            v.kind
        )
    };
    Diagnostic::new(
        ids::NOTHING_TO_DO,
        format!("nothing to connect with: {what}"),
    )
    .fix(format!("doze url {} gives its address", v.name))
}

/// A container or a service with no client: its `url` speaks something doze knows no client for, so its address is
/// said for another client; or its block writes no `url` (then the daemon gives it no variable, and the `http://` a
/// view may say for it is what Open opens), so nothing says what it speaks.
fn no_client_for_url(v: &InstanceView) -> Diagnostic {
    let (kind, name) = (&v.kind, &v.name);
    let written = v.url.split_once("://").filter(|_| !v.env_var.is_empty());
    let Some((scheme, _)) = written else {
        return Diagnostic::new(
            ids::NOTHING_TO_DO,
            format!(
                "nothing to connect with: {kind} {name} writes no url, so doze does not know what it speaks"
            ),
        )
        .fix(format!(
            "in doze.hcl give {kind} {name} a url, as in url = \"postgres://user:password@$HOST:$PORT/name\""
        ));
    };
    Diagnostic::new(
        ids::NOTHING_TO_DO,
        format!("nothing to connect with: doze knows no client for {scheme}://, which {name}'s url speaks"),
    )
    .note(format!("{name} is at {}", v.shown(&v.url)))
    .fix(format!("doze url {name} gives that address to another client"))
}

fn article(kind: &str) -> &'static str {
    if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// None of the client's programs is here, nor in its container when it is one.
fn missing(c: &ClientView, v: &InstanceView) -> Diagnostic {
    let name = &v.name;
    let tried = programs(c).collect::<Vec<_>>().join(" or ");
    if let Some(inside) = &c.inside {
        return Diagnostic::new(
            ids::COMMAND_UNRUNNABLE,
            format!("there is no client for {name}: no {tried} on PATH, and none in its container"),
        )
        .fix(format!(
            "install {} here, or look around in the container with doze containers exec -it {} sh",
            c.program, inside.container
        ));
    }
    Diagnostic::new(
        ids::COMMAND_UNRUNNABLE,
        format!("the client for {name} is not installed here: no {tried} on PATH"),
    )
    .note("the engine's own build has none for this platform, or it has not been fetched")
    .fix(format!(
        "install {}, or use doze url {name} with another client",
        c.program
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disabled block has no address, so the daemon says no url for it: that is what is said, not that the block writes
    /// none.
    #[test]
    fn a_disabled_block_is_said_to_be_disabled_whatever_it_writes() {
        for (kind, name) in [("container", "db"), ("service", "mail")] {
            let v = InstanceView {
                kind: kind.into(),
                name: name.into(),
                disabled: true,
                paused: true,
                ..InstanceView::default()
            };
            let d = no_client(&v);
            assert!(
                d.message.contains(&format!("{kind} {name} is disabled")),
                "{}",
                d.message
            );
            assert!(!format!("{d:?}").contains("a url"), "{d:?}");
            assert!(format!("{d:?}").contains("enabled = false"), "{d:?}");
        }
    }

    #[test]
    fn the_engines_own_build_comes_first_then_path_then_the_fallbacks() {
        let dir = std::env::temp_dir().join(format!("dz-connect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok();
        // A runnable file stands for the engine build's client: this test's own program, on every system.
        let own = std::env::current_exe().unwrap_or_default();
        let c = ClientView {
            program: "dz-no-such-client".into(),
            path: own.display().to_string(),
            fallbacks: vec!["/bin/sh".into(), "dz-no-such-fallback".into()],
            ..ClientView::default()
        };
        assert_eq!(find(&c, OsStr::new(""), None), Some(own.clone()));
        // Its build not there, or not runnable, or relative: the PATH, where neither is; a fallback given as a path is not
        // taken.
        let plain = dir.join("plain");
        std::fs::write(&plain, "").ok();
        for path in [plain.display().to_string(), "sh".into()] {
            let c = ClientView { path, ..c.clone() };
            assert_eq!(find(&c, dir.as_os_str(), None), None);
        }
        let gone = ClientView {
            path: dir.join("gone").display().to_string(),
            ..c.clone()
        };
        assert_eq!(find(&gone, dir.as_os_str(), None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
