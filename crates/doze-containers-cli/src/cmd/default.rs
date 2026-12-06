//! `default [--undo] [--dry-run]`: the machine's default Docker socket, `/var/run/docker.sock`, made a link to this
//! engine's, behind one administrator prompt; `--undo` puts back exactly what was there.
//!
//! Safety, in order:
//! 1. **Never take it from another engine.** What is there is read first (`docker::holder`): a link to Docker
//!    Desktop, OrbStack, Colima, Rancher Desktop, Podman or Lima, a Docker Engine's socket, or anything that cannot
//!    be named is refused, naming the holder, and nothing changes; a dead link to another engine too (that engine
//!    puts it back when it starts, and the two would take turns). On Linux a `docker.socket` unit is refused the
//!    same way. Only an empty path is taken.
//! 2. **Record before changing.** What was there is written to `<home>/containers/default-socket.json` before the
//!    script runs; the record goes again if the prompt is refused.
//! 3. **The script checks again as root**, right before it acts: if the path is no longer as it was seen, it stops
//!    and changes nothing (no race with an engine starting meanwhile).
//! 4. **`--undo` gives back only what is still ours**: the link must still point at this engine, and the record
//!    says what to restore; otherwise it refuses and says what it found.
//!
//! The socket's path comes through `Host::system_file`, so tests run every step on a temporary root.

use super::{Run, docker};
use crate::args::DefaultSocket as Args;
use crate::out::{Done, Outcome};
use crate::place::{self, Place};
use crate::render::socket::Changed;
use doze_containers_view::Problem;
use doze_containers_view::context::unwritable;
use doze_containers_view::default::{self as words, DefaultDid};
use doze_containers_view::docker::{DEFAULT_SOCKET, Holder};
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

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The script that takes the socket: it checks, as root, that the path is still as doze saw it.
pub(crate) fn take_script(socket: &str, was: Option<&str>, ours: &str) -> String {
    let p = quote(socket);
    let guard = match was {
        None => format!(
            "if [ -e {p} ] || [ -L {p} ]; then echo \"{socket} appeared since doze looked; nothing changed\" >&2; exit 3; fi"
        ),
        Some(old) => format!(
            "if [ \"$(readlink {p})\" != {} ]; then echo \"{socket} changed since doze looked; nothing changed\" >&2; exit 3; fi",
            quote(old)
        ),
    };
    format!(
        "set -e\n{guard}\nmkdir -p {}\nln -sfn {} {p}\n",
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

/// The script that gives it back: only while it still points at this engine.
pub(crate) fn undo_script(r: &Record) -> String {
    let p = quote(&r.socket);
    let guard = format!(
        "if [ \"$(readlink {p})\" != {} ]; then echo \"{} no longer points at Doze; nothing changed\" >&2; exit 3; fi",
        quote(&r.ours),
        r.socket
    );
    let act = match &r.was {
        None => format!("rm -f {p}"),
        Some(old) => format!("ln -sfn {} {p}", quote(old)),
    };
    format!("set -e\n{guard}\n{act}\n")
}

fn done(x: &Run<'_, '_>, did: &DefaultDid, socket: &str, ours: &str, script: Option<&str>) -> Done {
    let was = match did {
        DefaultDid::GaveBack { was } => was.clone(),
        _ => None,
    };
    let dry_run = matches!(did, DefaultDid::WouldTake | DefaultDid::WouldGiveBack);
    let fields = serde_json::json!({"path": socket, "ours": ours, "was": was, "did": did.word(),
        "dryRun": dry_run, "script": script});
    Done::ok(Changed {
        kind: "DefaultSocket",
        said: did.lines(socket, ours, x.person_home().as_deref(), x.inv),
        shown: None,
        fields: crate::out::object(fields),
    })
}

pub(crate) fn run(x: &mut Run<'_, '_>, a: &Args) -> Outcome {
    let place = Place::of(x.io);
    let socket = x.io.host.system_file(DEFAULT_SOCKET);
    let ours = place.docker_socket();
    let record = record_path(&x.io.home);
    if a.undo {
        return undo(x, a, &socket, &record);
    }
    let (at, to) = (socket.display().to_string(), ours.display().to_string());
    unit_holds(x, &at)?;
    let now = docker::holder(&socket, &ours);
    match now.holder {
        Holder::Doze => return Ok(done(x, &DefaultDid::AlreadyOurs, &at, &to, None)),
        Holder::None => {}
        _ => return Err(words::held(&now, x.inv)),
    }
    if std::fs::symlink_metadata(&ours).is_err() {
        return Err(place::down(
            x,
            &ours,
            &std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
    }
    let script = take_script(&at, None, &to);
    if a.dry_run {
        return Ok(done(x, &DefaultDid::WouldTake, &at, &to, Some(&script)));
    }
    let r = Record {
        socket: at.clone(),
        was: None,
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
    Ok(done(x, &DefaultDid::Took, &at, &to, None))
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

fn undo(x: &mut Run<'_, '_>, a: &Args, socket: &Path, record: &Path) -> Outcome {
    let at = socket.display().to_string();
    let Some(r) = std::fs::read(record)
        .ok()
        .and_then(|b| serde_json::from_slice::<Record>(&b).ok())
    else {
        return Err(words::nothing_to_give_back(&at, x.inv));
    };
    let now = docker::holder(socket, Path::new(&r.ours));
    if now.holder != Holder::Doze {
        return Err(words::no_longer_ours(&now, &record.display().to_string()));
    }
    let script = undo_script(&r);
    if a.dry_run {
        return Ok(done(
            x,
            &DefaultDid::WouldGiveBack,
            &r.socket,
            &r.ours,
            Some(&script),
        ));
    }
    x.io.host.privileged(&format!("give {at} back"), &script)?;
    let _ = std::fs::remove_file(record);
    let did = DefaultDid::GaveBack { was: r.was.clone() };
    Ok(done(x, &did, &r.socket, &r.ours, None))
}

fn write_record(path: &Path, r: &Record) -> Result<(), Problem> {
    let fail = |e: std::io::Error| unwritable(&path.display().to_string(), &e.to_string());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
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
        assert!(sh(&undo_script(&r)).0);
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
        assert!(sh(&undo_script(&r)).0);
        assert_eq!(
            std::fs::read_link(&socket).unwrap(),
            Path::new("/elsewhere/docker.sock")
        );

        // Not ours any more: the give-back refuses and leaves it.
        let (ok, said) = sh(&undo_script(&r));
        assert!(!ok && said.contains("no longer points at Doze"), "{said}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
