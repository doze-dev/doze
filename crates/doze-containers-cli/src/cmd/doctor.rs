//! `doctor [--quick]`: the rows that start nothing, then the real tests (a pull, a name lookup from inside a
//! container, a published port answering on this machine).
//!
//! The rows that start nothing: the socket answers (`engine.status`, never wakes); the host as the engine sees it
//! (`doze-containerd --doctor --json`: virtualization and APFS on a Mac, the kernel's features on Linux, the asset
//! manifest), so nothing of the engine is linked; the socket's path fits a Unix socket; the docker CLI on the PATH
//! (Doze brings none: the install line for this system); who holds the default socket; the `doze` context when
//! there is something to say about it. A missing engine is a warning here, not a failure: it is installed
//! separately.

use super::{Run, docker};
use crate::out::{Done, Outcome, View};
use crate::place::{self, Conn, Place};
use crate::render::checks::Checks;
use doze_containers_client::control::EngineView;
use doze_containers_client::daemon_runs;
use doze_containers_client::dirs::MAX_SOCKET_PATH;
use doze_containers_client::launchd::daemon_in;
use doze_containers_view::Container;
use doze_containers_view::doctor::{self, Check, State};
use std::path::PathBuf;

/// Where the engine's program is, as packaging puts it: an asset set named by `DOZE_CONTAINERS_ASSETS`, Doze.app's
/// `Contents/Resources/containers`, `<dir>/../libexec/doze-containers` beside a CLI-only install (and on Linux),
/// the Linux package's `/usr/libexec/doze-containers`, a script install's `/usr/local/lib/doze-containers`. The
/// first that has it.
pub(crate) fn program(x: &Run<'_, '_>) -> Option<PathBuf> {
    set_dirs(x)
        .iter()
        .map(|d| daemon_in(d))
        .find(|p| p.is_file())
}

/// Where an engine set may be, in the order [`program`] looks.
pub(crate) fn set_dirs(x: &Run<'_, '_>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(a) = x.io.var("DOZE_CONTAINERS_ASSETS") {
        dirs.push(PathBuf::from(a));
    }
    if let Some(exe) = x.io.host.exe() {
        let exe = exe.canonicalize().unwrap_or(exe);
        let text = exe.display().to_string();
        if let Some((app, _)) = text.split_once(".app/Contents/MacOS/") {
            dirs.push(PathBuf::from(format!(
                "{app}.app/Contents/Resources/containers"
            )));
        } else if let Some(bin) = exe.parent() {
            dirs.push(bin.join("../libexec/doze-containers"));
        }
    }
    if cfg!(target_os = "linux") {
        // The package's place (Fedora labels /usr/libexec bin_t), then a script install's.
        dirs.push(x.io.host.system_file("/usr/libexec/doze-containers"));
        dirs.push(x.io.host.system_file("/usr/local/lib/doze-containers"));
    }
    dirs
}

/// The rows that start nothing, and whether the engine answered.
fn rows(x: &mut Run<'_, '_>) -> (Vec<Check>, bool) {
    let place = place::of(x.io);
    let socket = place.socket();
    let answer = Conn::open(x, &place).and_then(|mut c| c.status());
    let mut engine = doctor::engine_row(
        answer.as_ref(),
        &socket.display().to_string(),
        x.person_home().as_deref(),
        doze_containers_view::Os::here(),
        x.inv,
    );
    // One that is not there is installed or started; one that runs and says nothing is broken.
    if answer.is_err() && daemon_runs(&socket) {
        engine.state = State::Fail;
    }
    let mut out = vec![engine];
    if let Ok(v) = &answer {
        out.extend(doctor::notices(v, &told_of(x, &place, v), x.inv));
    }
    if cfg!(target_os = "macos")
        && let Some(row) = super::mac::job_row(x)
    {
        out.push(row);
    }
    #[cfg(target_os = "macos")]
    out.extend(super::mac_names::rows(x));
    out.extend(host_rows(x, &place));
    out.push(doctor::socket_path(
        socket.as_os_str().len(),
        MAX_SOCKET_PATH,
    ));
    let facts = docker::facts(x, &place, true);
    out.push(doctor::docker_row(&facts));
    out.push(doctor::default_socket(&facts, x.inv));
    out.extend(doctor::context(&facts, x.inv));
    (out, answer.is_ok())
}

/// The containers, for the names in what `v` says needs the person; asked only when something does.
fn told_of(x: &mut Run<'_, '_>, place: &Place, v: &EngineView) -> Vec<Container> {
    if v.needs_you.is_empty() {
        return Vec::new();
    }
    let asked = Conn::open(x, place).and_then(|mut c| c.containers());
    asked.unwrap_or_default()
}

/// The host as the engine sees it, from `doze-containerd --doctor --json` (its own `socket path` row is ours).
fn host_rows(x: &Run<'_, '_>, place: &Place) -> Vec<Check> {
    let Some(program) = program(x) else {
        return vec![doctor::program_missing(
            doze_containers_view::Os::here(),
            x.inv,
        )];
    };
    let assets = program
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let args: Vec<String> = [
        "--assets",
        &assets,
        "--doctor",
        "--json",
        "--run",
        &place.run.display().to_string(),
        "--data",
        &place.data.display().to_string(),
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    let report =
        x.io.host
            .output(&program, &args)
            .ok()
            .and_then(|(_, out)| serde_json::from_slice::<serde_json::Value>(&out).ok());
    let Some(report) = report else {
        return vec![doctor::host_unanswered(&program.display().to_string())];
    };
    let field = |c: &serde_json::Value, k: &str| c.get(k).cloned().unwrap_or_default();
    report
        .get("checks")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| field(c, "name") != "socket path")
        .map(|c| {
            doctor::host_row(
                field(c, "name").as_str().unwrap_or("host"),
                field(c, "found").as_str(),
                field(c, "required").as_bool().unwrap_or(true),
                field(c, "detail").as_str().unwrap_or_default(),
            )
        })
        .collect()
}

pub(crate) fn run(x: &mut Run<'_, '_>, quick: bool) -> Outcome {
    let repaired = if quick { Vec::new() } else { names(x) };
    let (mut checks, answered) = rows(x);
    checks.extend(repaired);
    // An engine that answers is tested, whatever it says of itself: the tests are what tells whether it works.
    if !quick && !answered {
        checks.push(doctor::not_tested("the engine does not answer"));
    }
    if !quick && answered {
        if x.io.term.stderr && !x.mode.v2 && !x.mode.quiet {
            let note =
                "  the real tests: the engine wakes, an image is pulled, two containers run…";
            let _ = writeln!(x.io.err, "{}", x.mode.err().dim(note));
        }
        let place = place::of(x.io);
        checks.extend(super::live::live(x, &place));
    }
    let (_, problem) = doctor::verdict(&checks);
    // The verdict line says the failures to a person; a document's reader gets the error document.
    let problem = problem.filter(|p| x.mode.v2 || p.code.partial());
    let failed = checks.iter().any(|c| !c.ok());
    let done = Done {
        view: View::of(Checks(checks)),
        problem,
    };
    if failed && done.problem.is_none() {
        return Ok(Done {
            problem: Some(silent_failure()),
            ..done
        });
    }
    Ok(done)
}

/// Before the checks, on a Mac where names are `dzc`'s: what can be put right with no password is, and what needs one
/// is offered. The rows of the repairs tried; how the offer went is said at once, and the checks then say what stands.
#[cfg(target_os = "macos")]
fn names(x: &mut Run<'_, '_>) -> Vec<Check> {
    use super::mac_names::{self, Went};
    let repaired = mac_names::unasked(x);
    let went = mac_names::turn_on(x);
    let ran = matches!(
        went,
        Went::On(_) | Went::OnUntrusted(_) | Went::NoHttps { ran: true, .. } | Went::Failed(..)
    );
    if ran && !x.mode.quiet && !x.mode.v2 {
        let text = x.mode.err().block(&went.lines(x));
        let _ = writeln!(x.io.err, "{text}");
    }
    repaired
}

#[cfg(not(target_os = "macos"))]
fn names(_: &mut Run<'_, '_>) -> Vec<Check> {
    Vec::new()
}

/// The exit code of failed checks with nothing more said: the rows and the verdict line said it.
fn silent_failure() -> doze_containers_view::Problem {
    doze_containers_view::Problem {
        plain: true,
        message: String::new(),
        ..doze_containers_view::Problem::new(
            doze_containers_view::problem::codes::CHECKS_FAILED,
            "",
        )
    }
}
