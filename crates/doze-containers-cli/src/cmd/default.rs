//! `default [--undo] [--dry-run]`: the machine's default Docker socket, `/var/run/docker.sock`, made a link to this
//! engine's, behind one administrator prompt; `--undo` puts back exactly what was there.
//!
//! Safety, in order:
//! 1. **Never take it from another engine.** What is there is read first (`docker::holder`), and what is done is
//!    the view's table (`doze_containers_view::default::decide`): a path something answers on is refused; a dead
//!    link to a runtime that is installed, or may be, is refused (it puts it back when it starts, and the two
//!    would take turns); a real socket file or a link of unknown origin is refused. On Linux a `docker.socket`
//!    unit is refused the same way. Only an empty path is taken, or a dead link whose runtime is no longer
//!    installed (`docker::installed`): a leftover, recorded so `--undo` puts it back exactly. There is no force.
//! 2. **Record before changing.** What was there is written to `<home>/containers/default-socket.json` before the
//!    script runs; the record goes again if the prompt is refused.
//! 3. **The script checks again as root**, right before it acts: if the path is no longer as it was seen, it stops
//!    and changes nothing (no race with an engine starting meanwhile).
//! 4. **`--undo` gives back only what is still ours**: the link must still point at this engine, and the record
//!    says what to restore; otherwise it refuses and says what it found.
//!
//! The socket's path comes through `Host::system_file`, so tests run every step on a temporary root.

use super::install_plan::{quote, say};
use super::{Run, docker};
use crate::args::DefaultSocket as Args;
use crate::out::{Done, Outcome};
use crate::place;
use crate::render::socket::Changed;
use doze_containers_view::Problem;
use doze_containers_view::context::unwritable;
use doze_containers_view::default::{self as words, Decision, DefaultDid};
use doze_containers_view::docker::DEFAULT_SOCKET;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The systemd units that mean a Docker Engine owns the default socket on Linux.
const UNITS: &[&str] = &[
    "/etc/systemd/system/docker.socket",
    "/usr/lib/systemd/system/docker.socket",
    "/lib/systemd/system/docker.socket",
];

/// What was at the default socket before doze took it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    /// The default socket's path.
    pub socket: String,
    /// The link that was there; `None`: nothing was.
    pub was: Option<String>,
    /// What doze pointed it at.
    pub ours: String,
}

pub(crate) fn record_path(home: &Path) -> PathBuf {
    home.join("containers").join("default-socket.json")
}

/// What doze's take of the default socket left to give back, as its record says; none when it took nothing.
pub(super) fn taken(home: &Path) -> Option<Record> {
    let bytes = std::fs::read(record_path(home)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

impl Record {
    /// Whether `socket`, the machine's default one, is doze's to give back: the link there leads to `ours`, this engine's
    /// own socket, and the record is of that take. The record is a file that anything running as the person can write, so
    /// it is believed only where it agrees with both. No connection is made: one could start the engine.
    pub(super) fn ours(&self, socket: &Path, ours: &Path) -> bool {
        Path::new(&self.socket) == socket
            && Path::new(&self.ours) == ours
            && std::fs::read_link(socket).is_ok_and(|to| to == ours)
    }
}

/// The script that takes the socket: it checks, as root, that the path is still as doze saw it.
pub(crate) fn take_script(socket: &str, was: Option<&str>, ours: &str) -> String {
    let p = quote(socket);
    let guard = match was {
        None => format!(
            "if [ -e {p} ] || [ -L {p} ]; then {}; exit 3; fi",
            say(&format!(
                "{socket} appeared since doze looked; nothing changed"
            ))
        ),
        Some(old) => format!(
            "if [ \"$(readlink {p})\" != {} ]; then {}; exit 3; fi",
            quote(old),
            say(&format!(
                "{socket} changed since doze looked; nothing changed"
            ))
        ),
    };
    format!(
        "set -e\n{guard}\nmkdir -p {}\nln -sfn -- {} {p}\n",
        quote(
            &Path::new(socket)
                .parent()
                .unwrap_or(Path::new("/"))
                .display()
                .to_string()
        ),
        quote(ours)
    )
}

/// The script that gives `socket` back: only while it still points at this engine's own socket, `ours`.
pub(crate) fn undo_script(socket: &str, was: Option<&str>, ours: &str) -> String {
    let p = quote(socket);
    let guard = format!(
        "if [ \"$(readlink {p})\" != {} ]; then {}; exit 3; fi",
        quote(ours),
        say(&format!(
            "{socket} no longer points at Doze; nothing changed"
        ))
    );
    let act = match was {
        None => format!("rm -f {p}"),
        Some(old) => format!("ln -sfn -- {} {p}", quote(old)),
    };
    format!("set -e\n{guard}\n{act}\n")
}

fn done(x: &Run<'_, '_>, did: &DefaultDid, socket: &str, ours: &str, script: Option<&str>) -> Done {
    let was = match did {
        DefaultDid::GaveBack { was } => was.clone(),
        _ => None,
    };
    done_with(x, did, socket, ours, script, was.as_deref())
}

/// [`done`], with the link that was (or is) there.
fn done_with(
    x: &Run<'_, '_>,
    did: &DefaultDid,
    socket: &str,
    ours: &str,
    script: Option<&str>,
    was: Option<&str>,
) -> Done {
    let dry_run = matches!(
        did,
        DefaultDid::WouldTake { .. } | DefaultDid::WouldGiveBack
    );
    let leftover = match did {
        DefaultDid::WouldTake { leftover } | DefaultDid::Took { leftover } => {
            leftover.map(|h| h.word())
        }
        _ => None,
    };
    let fields = serde_json::json!({"path": socket, "ours": ours, "was": was, "did": did.word(),
        "dryRun": dry_run, "script": script, "leftover": leftover});
    Done::ok(Changed {
        kind: "DefaultSocket",
        said: did.lines(socket, ours, x.person_home().as_deref(), x.inv),
        shown: None,
        fields: crate::out::object(fields),
    })
}

pub(crate) fn run(x: &mut Run<'_, '_>, a: &Args) -> Outcome {
    let place = place::of(x.io);
    let socket = x.io.host.system_file(DEFAULT_SOCKET);
    let ours = place.docker_socket();
    let record = record_path(&x.io.home);
    if a.undo {
        return undo(x, a, &socket, &ours, &record);
    }
    let (at, to) = (socket.display().to_string(), ours.display().to_string());
    unit_holds(x, &at)?;
    let now = docker::holder(&socket, &ours);
    let leftover = match words::decide(&now, docker::installed(x, now.holder)) {
        Decision::AlreadyOurs => return Ok(done(x, &DefaultDid::AlreadyOurs, &at, &to, None)),
        Decision::Refuse(why) => return Err(words::held(&now, why, x.inv)),
        Decision::Take { leftover } => leftover,
    };
    // What is there now (nothing, or the leftover's link): the script checks it again as root, and the record
    // keeps it for --undo.
    let was = leftover.and(now.target.clone());
    if std::fs::symlink_metadata(&ours).is_err() {
        return Err(place::down(
            x,
            &ours,
            &std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
    }
    let script = take_script(&at, was.as_deref(), &to);
    if a.dry_run {
        let did = DefaultDid::WouldTake { leftover };
        return Ok(done_with(x, &did, &at, &to, Some(&script), was.as_deref()));
    }
    let r = Record {
        socket: at.clone(),
        was: was.clone(),
        ours: to.clone(),
    };
    write_record(&record, &r)?;
    if let Err(d) =
        x.io.host
            .privileged(&format!("point {at} at Doze Containers"), &script)
    {
        let _ = std::fs::remove_file(&record);
        return Err(d);
    }
    let did = DefaultDid::Took { leftover };
    Ok(done_with(x, &did, &at, &to, None, was.as_deref()))
}

/// On Linux, a `docker.socket` unit means a Docker Engine owns the default socket, running or not.
fn unit_holds(x: &Run<'_, '_>, socket: &str) -> Result<(), Problem> {
    if !cfg!(target_os = "linux") {
        return Ok(());
    }
    match UNITS
        .iter()
        .map(|u| x.io.host.system_file(u))
        .find(|u| u.exists())
    {
        None => Ok(()),
        Some(unit) => Err(words::unit_holds(
            &unit.display().to_string(),
            socket,
            x.inv,
        )),
    }
}

fn undo(x: &mut Run<'_, '_>, a: &Args, socket: &Path, engine: &Path, record: &Path) -> Outcome {
    let at = socket.display().to_string();
    let Some(r) = taken(&x.io.home) else {
        return Err(words::nothing_to_give_back(&at, x.inv));
    };
    if !r.ours(socket, engine) {
        let now = docker::holder(socket, engine);
        return Err(words::no_longer_ours(&now, &record.display().to_string()));
    }
    let to = engine.display().to_string();
    let script = undo_script(&at, r.was.as_deref(), &to);
    if a.dry_run {
        return Ok(done(x, &DefaultDid::WouldGiveBack, &at, &to, Some(&script)));
    }
    x.io.host.privileged(&format!("give {at} back"), &script)?;
    let _ = std::fs::remove_file(record);
    let did = DefaultDid::GaveBack { was: r.was.clone() };
    Ok(done(x, &did, &at, &to, None))
}

fn write_record(path: &Path, r: &Record) -> Result<(), Problem> {
    let fail = |e: std::io::Error| unwritable(&path.display().to_string(), &e.to_string());
    if let Some(dir) = path.parent() {
        doze_os::fs::create_private(dir).map_err(fail)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(r).unwrap_or_default()).map_err(fail)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use std::process::Command;

    fn sh(script: &str) -> (bool, String) {
        let out = Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// The take and give-back scripts, run for real on a temporary root (no root needed there): an empty path is
    /// taken and given back to empty; a path that appeared meanwhile is not touched; a link that changed after the
    /// take is not given back.
    #[test]
    fn the_scripts_round_trip_and_refuse_a_path_that_moved() {
        let root = std::env::temp_dir().join(format!("dzc-default-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let socket = root.join("var/run/docker.sock").display().to_string();
        let ours = root.join("engine/docker.sock").display().to_string();
        let (ok, _) = sh(&take_script(&socket, None, &ours));
        assert!(ok);
        assert_eq!(
            std::fs::read_link(&socket).unwrap().display().to_string(),
            ours
        );
        let r = Record {
            socket: socket.clone(),
            was: None,
            ours: ours.clone(),
        };
        assert!(sh(&undo_script(&socket, r.was.as_deref(), &ours)).0);
        assert!(
            std::fs::symlink_metadata(&socket).is_err(),
            "given back to nothing"
        );

        // Something appeared between the look and the script: refused, left alone.
        std::os::unix::fs::symlink("/elsewhere/docker.sock", &socket).unwrap();
        let (ok, said) = sh(&take_script(&socket, None, &ours));
        assert!(!ok && said.contains("appeared since doze looked"), "{said}");
        assert_eq!(
            std::fs::read_link(&socket).unwrap(),
            Path::new("/elsewhere/docker.sock")
        );

        // A link that was there is restored exactly.
        let r = Record {
            socket: socket.clone(),
            was: Some("/elsewhere/docker.sock".into()),
            ours: ours.clone(),
        };
        assert!(sh(&take_script(&socket, r.was.as_deref(), &ours)).0);
        // The take run a second time finds the path is no longer the leftover it saw: it stops, and the link
        // stays ours (taking twice is taking once).
        let (ok, said) = sh(&take_script(&socket, r.was.as_deref(), &ours));
        assert!(!ok && said.contains("changed since doze looked"), "{said}");
        assert_eq!(
            std::fs::read_link(&socket).unwrap().display().to_string(),
            ours
        );
        assert!(sh(&undo_script(&socket, r.was.as_deref(), &ours)).0);
        assert_eq!(
            std::fs::read_link(&socket).unwrap(),
            Path::new("/elsewhere/docker.sock")
        );

        // Not ours any more: the give-back refuses and leaves it.
        let (ok, said) = sh(&undo_script(&socket, r.was.as_deref(), &ours));
        assert!(!ok && said.contains("no longer points at Doze"), "{said}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Values a shell would run, end a quote at or break a line at come out as they went in: nothing of them runs.
    #[test]
    fn no_value_runs_in_either_script() {
        let root = std::env::temp_dir().join(format!("dzc-hostile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ran = root.join("ran");
        let touch = format!("touch {}", ran.display());
        for bad in [
            format!("$({touch})"),
            format!("`{touch}`"),
            format!("\"; {touch}; echo \""),
            format!("'; {touch}; echo '"),
            format!("a\n{touch}\nb"),
            "with a space".to_owned(),
            "-f".to_owned(),
        ] {
            // Each value in each place, when the script acts and when it refuses.
            let socket = format!("{}/{}", root.display(), bad.replace('/', "_"));
            for (was, ours) in [
                (Some(bad.as_str()), "/ours"),
                (None, bad.as_str()),
                (Some("/old"), bad.as_str()),
            ] {
                let _ = std::fs::remove_file(&socket);
                if let Some(was) = was {
                    std::os::unix::fs::symlink(was, &socket).unwrap();
                }
                let (ok, said) = sh(&take_script(&socket, was, ours));
                assert!(ok, "{bad:?}: {said}");
                assert_eq!(std::fs::read_link(&socket).unwrap(), Path::new(ours));
                let (ok, said) = sh(&take_script(&socket, Some("/not this"), ours));
                assert!(!ok && said.contains(&socket), "{bad:?}: {said}");
                let (ok, said) = sh(&take_script(&socket, None, ours));
                assert!(!ok && said.contains(&socket), "{bad:?}: {said}");
                let (ok, said) = sh(&undo_script(&socket, was, "/not this"));
                assert!(!ok && said.contains(&socket), "{bad:?}: {said}");
                let (ok, said) = sh(&undo_script(&socket, was, ours));
                assert!(ok, "{bad:?}: {said}");
                let now = std::fs::read_link(&socket).ok();
                assert_eq!(now.as_deref(), was.map(Path::new), "{bad:?}");
                assert!(!ran.exists(), "{bad:?} ran");
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A record is believed only where it names the machine's socket, this engine's own, and the link agrees.
    #[test]
    fn a_record_that_is_not_of_this_engine_gives_nothing_back() {
        let root = std::env::temp_dir().join(format!("dzc-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (socket, engine) = (root.join("docker.sock"), root.join("run/docker.sock"));
        let other = root.join("other.sock");
        for (at, ours, to, yes) in [
            (&socket, &engine, &engine, true),
            (&socket, &other, &other, false),
            (&socket, &engine, &other, false),
            (&socket, &other, &engine, false),
            (&other, &engine, &engine, false),
        ] {
            let _ = std::fs::remove_file(&socket);
            std::os::unix::fs::symlink(to, &socket).unwrap();
            let r = Record {
                socket: at.display().to_string(),
                was: None,
                ours: ours.display().to_string(),
            };
            assert_eq!(r.ours(&socket, &engine), yes, "{r:?} → {}", to.display());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
