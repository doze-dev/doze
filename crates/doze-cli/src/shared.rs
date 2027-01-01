//! The containers that projects share, as doze's own daemon for them has them. A project's daemon says only that it uses
//! one, so what is shown of it is read there and folded in ([`doze_control::shared::said`]), and what is done to it is
//! asked there, for every project at once (`doze containers …`). That daemon ends by itself when nothing uses them for a
//! while: it is started again for what is done, and never for a question, which its record on the disk then answers.

use crate::diag::{Diagnostic, ids};
use crate::stack::{READ_TIMEOUT as READ, daemon_error};
use doze_containers_cli::{
    Agreed, Container, SharedAct, SharedContainer, StackVerb, Told, Unwritten, here, put_down,
    stack_of,
};
use doze_control::shared::{Owner, Stands};
use doze_control::skew::{Skew, shared_skew};
use doze_control::{
    Backoff, Client, Connection, Error, Follow, FollowEvent, Frame, InstanceView, ShareProject,
    Snapshot, Subscription, Topic, Verb, shared,
};
use doze_daemon::share::{OnDisk, ask_daemon, list_on_disk};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Said of each container after a crash of it, as nobody looked after them since.
const CRASHED: &str =
    "doze's daemon for shared containers ended unexpectedly, so the state is not known";

/// A connection to it; `None` while it is not running.
pub(crate) fn open(home: &Path, timeout: Duration) -> Result<Option<Connection>, Diagnostic> {
    dial(home, timeout).map_err(|e| refused(home, &e))
}

/// Why it did not say anything, for a person.
fn refused(home: &Path, e: &Error) -> Diagnostic {
    match silence(home, e) {
        Some(why) => unanswered(&why),
        None => daemon_error(e, None),
    }
}

/// The first line of `why` is what is wrong, the rest the way out.
fn unanswered(why: &str) -> Diagnostic {
    let (what, way) = why
        .split_once('\n')
        .unwrap_or((why, "try again in a moment"));
    Diagnostic::new(ids::DAEMON_REFUSED, what).fix(way)
}

/// What is said of it when `e` is that it runs and does not answer.
fn silence(home: &Path, e: &Error) -> Option<String> {
    let why = match e {
        Error::NoHello(why) => why.clone(),
        Error::Timeout(within) => format!("it said nothing for {}s", within.as_secs()),
        _ => return None,
    };
    let pid = doze_projects::daemon_pid(&doze_projects::shared::key(home));
    let pid = pid.filter(|p| p.alive).map(|p| p.pid);
    Some(shared::silence(pid, &why))
}

fn dial(home: &Path, timeout: Duration) -> Result<Option<Connection>, Error> {
    let client = Client::socket(doze_projects::shared::key(home).socket())
        .named("cli")
        .with_timeout(Some(timeout));
    match client.dial() {
        Ok(conn) => Ok(Some(conn)),
        Err(Error::Connect(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Fills in what that daemon says of its containers among `all`: the port it serves each on, while it answers, and which
/// it put down.
pub(crate) fn tell(home: &Path, all: &mut [Container]) {
    let live = open(home, READ).ok().flatten();
    let live = live.and_then(|conn| conn.snapshot().ok());
    let answers = live.is_some();
    let Some(said) = live.or_else(|| read(home)) else {
        return;
    };
    for c in all {
        let Some((_, name)) = stack_of(c).filter(|(s, _)| s == doze_projects::shared::NAME) else {
            continue;
        };
        let Some(v) = shared::container(&said.instances, &name) else {
            continue;
        };
        c.told = told(c, v, answers);
    }
}

/// What `v`, of that daemon or of the record it left, says of the engine's `c`. A record serves no port.
fn told(c: &Container, v: &InstanceView, answers: bool) -> Told {
    let asleep = doze_control::words::look(v) == doze_display::Look::Asleep;
    Told {
        port: answers.then(|| here(&v.address)).flatten(),
        rests: asleep && put_down(c) == Some(true),
        at_localhost: c.told.at_localhost,
    }
}

/// That daemon as it was last heard, or the record it left, and how it stands.
#[derive(Debug, Clone, Default)]
struct Heard {
    stands: Stands,
    said: Snapshot,
    /// It answers, and is an older doze than this one: in words, with what ends it.
    older: Option<Skew>,
}

impl Heard {
    fn new(stands: Stands, said: Snapshot) -> Heard {
        Heard {
            stands,
            said,
            older: None,
        }
    }

    fn silent(stands: Stands) -> Heard {
        Heard::new(stands, Snapshot::default())
    }
}

/// Everything it says, or its record while it is not running; `None` when neither can be read: what is asked about is
/// then said without it.
fn read(home: &Path) -> Option<Snapshot> {
    asked(home).ok()
}

/// [`read`], and why not.
fn asked(home: &Path) -> Result<Snapshot, Diagnostic> {
    let heard = hear(home).map_err(|e| refused(home, &e))?;
    match heard.stands {
        Stands::Silent(why) => Err(unanswered(&why)),
        Stands::Unread(why) => Err(Diagnostic::new(ids::DAEMON_REFUSED, why)),
        Stands::Away => Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            "doze's daemon for shared containers is starting or stopping",
        )
        .fix("try again in a moment")),
        Stands::Answers | Stands::Stopped | Stands::Crashed => Ok(heard.said),
    }
}

/// `said`: what it runs; not known, nobody is told how to end it.
fn older_of(home: &Path, conn: &Connection, said: Option<&Snapshot>) -> Option<Skew> {
    let pid = doze_projects::daemon_pid(&doze_projects::shared::key(home));
    let pid = pid.filter(|p| p.alive && said.is_some()).map(|p| p.pid);
    let runs = said.map(|s| s.instances.as_slice()).unwrap_or_default();
    shared_skew(conn.daemon(), &crate::ctx::build(), (pid, runs))
}

/// That it runs, and is an older doze than this one.
pub(crate) fn older(home: &Path) -> Option<Skew> {
    let conn = dial(home, READ).ok().flatten()?;
    older_of(home, &conn, conn.snapshot().ok().as_ref())
}

/// How it stands, with what it or its record says.
fn hear(home: &Path) -> Result<Heard, Error> {
    let said = |conn: &Connection| {
        conn.snapshot().map(|said| Heard {
            older: older_of(home, conn, Some(&said)),
            ..Heard::new(Stands::Answers, said)
        })
    };
    if let Some(conn) = dial(home, READ)? {
        return said(&conn);
    }
    Ok(match list_on_disk(home) {
        Some(Ok(on_disk)) => {
            let stands = if on_disk.crashed {
                Stands::Crashed
            } else {
                Stands::Stopped
            };
            Heard::new(stands, recorded(on_disk))
        }
        Some(Err(why)) => Heard::silent(Stands::Unread(why)),
        // It came up between the two looks, or is coming up and cannot say yet.
        None => match dial(home, READ)? {
            Some(conn) => said(&conn)?,
            None => Heard::silent(Stands::Away),
        },
    })
}

/// [`hear`]; one that answers otherwise than it should is away.
fn heard(home: &Path) -> Heard {
    hear(home)
        .unwrap_or_else(|e| Heard::silent(silence(home, &e).map_or(Stands::Away, Stands::Silent)))
}

/// What the record says, as the daemon would.
fn recorded(on_disk: OnDisk) -> Snapshot {
    let mut instances = on_disk.instances;
    if on_disk.crashed {
        for v in instances.iter_mut().filter(|v| v.last_error.is_empty()) {
            CRASHED.clone_into(&mut v.last_error);
        }
    }
    Snapshot {
        instances,
        ..Snapshot::default()
    }
}

/// `views` of one stack, with the state of each shared container among them. `running` says whether doze runs the stack:
/// one that it does not run reads as its doze.hcl has it where nothing is known of a container. That daemon's silence comes
/// back, or that it is an older doze's, with the way out, for whoever has more room than a row.
pub(crate) fn fold(home: &Path, views: &mut [InstanceView], running: bool) -> Option<String> {
    if views.iter().all(|v| v.shared.is_empty()) {
        return None;
    }
    let heard = heard(home);
    fold_of(&heard, views, running);
    match heard.stands {
        Stands::Silent(why) => Some(why.replace('\n', ". ")),
        _ => heard.older.map(|s| format!("{}. {}", s.text, s.detail)),
    }
}

/// [`fold`], with what that daemon was last heard to say.
fn fold_of(heard: &Heard, views: &mut [InstanceView], running: bool) {
    let owner = Owner::new(&heard.stands, &heard.said);
    for v in views.iter_mut().filter(|v| !v.shared.is_empty()) {
        let known = shared::container(owner.instances, &v.shared).is_some();
        if running || known {
            *v = shared::said(v, running, owner);
        }
    }
}

/// That daemon followed, for a view that is drawn again as things change (`status -w`).
pub(crate) struct Followed {
    home: PathBuf,
    follow: Follow,
    owner: Heard,
}

impl Followed {
    /// Follows it when one of `views` is a shared container.
    pub(crate) fn of(home: &Path, views: &[InstanceView]) -> Option<Followed> {
        if views.iter().all(|v| v.shared.is_empty()) {
            return None;
        }
        let client = Client::socket(doze_projects::shared::key(home).socket()).named("cli");
        Some(Followed {
            home: home.to_owned(),
            follow: client.follow(Subscription::to(&[Topic::Instances]), Backoff::default()),
            owner: heard(home),
        })
    }

    /// Takes in what it said since the last look; whether there is something new to draw.
    pub(crate) fn heard(&mut self) -> bool {
        let mut new = false;
        while let Ok(e) = self.follow.events().try_recv() {
            new |= match e {
                FollowEvent::Frame(f) => self.take(*f),
                FollowEvent::Down { .. } => {
                    let before = std::mem::replace(&mut self.owner, heard(&self.home));
                    before.stands != self.owner.stands
                        || before.said.instances != self.owner.said.instances
                }
                FollowEvent::Live | FollowEvent::Connecting { .. } => false,
            };
        }
        new
    }

    fn take(&mut self, f: Frame) -> bool {
        if f.known_topic() != Some(Topic::Instances) {
            return false;
        }
        if self.owner.stands != Stands::Answers {
            // It was not there, and is now: a frame does not say how long its containers sit idle.
            self.owner = heard(&self.home);
            return !matches!(self.owner.stands, Stands::Away | Stands::Silent(_));
        }
        let owner = &mut self.owner.said;
        let before = owner.instances.clone();
        if f.snapshot {
            owner.instances = f.instances;
        } else {
            for v in f.instances {
                match owner.instances.iter_mut().find(|o| o.name == v.name) {
                    Some(old) => *old = v,
                    None => owner.instances.push(v),
                }
            }
            owner.instances.retain(|v| !f.removed.contains(&v.name));
        }
        owner.instances != before
    }

    /// [`fold`], of a stack that runs.
    pub(crate) fn fold(&self, views: &mut [InstanceView]) {
        fold_of(&self.owner, views, true);
    }
}

/// That what stops one project leaves the shared containers `names` to the others; `None` when there are none.
pub(crate) fn left(names: &[String]) -> Option<String> {
    let last = names.last()?;
    Some(match names.len() {
        1 => format!("the shared container {last} was left as it is: other projects may use it"),
        _ => format!(
            "the shared containers {} were left as they are: other projects may use them",
            names.join(", ")
        ),
    })
}

/// Refuses `act` on a block of `names` that is a shared container: it is every project's that uses it, and one of them
/// does not stop it for the others. Nothing was done, nor started, for the other names either.
pub(crate) fn not_for_one(
    views: &[InstanceView],
    names: &[String],
    act: SharedAct,
) -> Result<(), Diagnostic> {
    let hit = |v: &&InstanceView| !v.shared.is_empty() && names.contains(&v.name);
    let Some(v) = views.iter().find(hit) else {
        return Ok(());
    };
    Err(Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!(
            "{} is the shared container {}, which other projects may use too: nothing was done",
            v.name, v.shared
        ),
    )
    .note("the command below is for all of them")
    .fix(act.cmd(&v.shared, &doze_containers_cli::Invocation::doze())))
}

/// Refuses to pin a block of `names` that is a shared container.
pub(crate) fn no_pin(views: &[InstanceView], names: &[String]) -> Result<(), Diagnostic> {
    let hit = |v: &&InstanceView| !v.shared.is_empty() && names.contains(&v.name);
    let Some(v) = views.iter().find(hit) else {
        return Ok(());
    };
    Err(Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!(
            "{} is the shared container {}, and one project cannot keep it awake: nothing was done",
            v.name, v.shared
        ),
    )
    .fix("sleep = \"never\" in its block, in every project that uses it"))
}

/// Every one of them, with the projects that use it.
pub(crate) fn all(home: &Path) -> Result<Vec<SharedContainer>, Diagnostic> {
    Ok(asked(home)?.instances.iter().map(container).collect())
}

fn container(v: &InstanceView) -> SharedContainer {
    SharedContainer {
        name: v.name.clone(),
        projects: projects(&v.used_by),
        unwritten: v.used_by.iter().filter_map(unwritten).collect(),
        gone: v.once_used_by.iter().map(gone).collect(),
        connections: u64::try_from(v.conns).unwrap_or(0),
        asleep: doze_control::words::look(v) == doze_display::Look::Asleep,
        trouble: if crate::cmd::status::awake(&v.state) {
            String::new()
        } else {
            doze_display::first_line(&v.last_error).to_owned()
        },
    }
}

fn unwritten(p: &ShareProject) -> Option<Unwritten> {
    Some(Unwritten {
        said: doze_projects::shared::no_file(&p.name, &p.dir)?,
        dir: p.dir.clone(),
    })
}

/// `shop used it, from /code/shop, which is gone`.
fn gone(p: &ShareProject) -> String {
    format!("{} used it, from {}, which is gone", p.name, p.dir)
}

/// The projects by name, with the folder of each whose name another has too.
fn projects(all: &[ShareProject]) -> Vec<String> {
    let twice = |p: &ShareProject| all.iter().filter(|o| o.name == p.name).count() > 1;
    let said = |p: &ShareProject| match twice(p) {
        true => format!("{} ({})", p.name, p.dir),
        false => p.name.clone(),
    };
    all.iter().map(said).collect()
}

/// Has it do `act` to its container `name`, started as `exe` first when it is not running. It takes as long as it takes:
/// a restart until the container is ready. What that daemon says of it, if anything.
pub(crate) fn act(
    home: &Path,
    exe: Option<PathBuf>,
    name: &str,
    (act, agreed): (SharedAct, &Agreed),
) -> Result<String, Diagnostic> {
    // It put them all to sleep as it stopped. After a crash one may still be awake, and it is the one to look.
    if act == SharedAct::Sleep
        && matches!(list_on_disk(home), Some(Ok(OnDisk { crashed: false, .. })))
    {
        return Ok(String::new());
    }
    // One that was emptied or deleted may be somebody's new one by the time a second asking gets there.
    let twice = !matches!(
        act,
        SharedAct::Reset | SharedAct::Remove | SharedAct::Delete
    );
    to_daemon(home, exe, (name, act.word()), twice, |conn| match act {
        SharedAct::Restart => starts(conn, home, Verb::Restart, name).map(|()| String::new()),
        _ => ask(conn, name, act, agreed),
    })
}

/// `verb`, which starts its container `name`, waited for as any call is, and for as long as its image is on its way.
fn starts(conn: &Connection, home: &Path, verb: Verb, name: &str) -> Result<(), Error> {
    let within = conn.timeout().unwrap_or(doze_control::CALL_TIMEOUT);
    crate::cmd::ask::Asker::within(conn.clone(), home, within).verb_done(verb, name)
}

/// A verb of the engine's side on one of them (`doze containers top`), as [`act`].
pub(crate) fn verb(
    home: &Path,
    exe: Option<PathBuf>,
    name: &str,
    verb: StackVerb,
) -> Result<(), Diagnostic> {
    let does = match verb {
        StackVerb::Sleep => SharedAct::Sleep,
        StackVerb::Off => SharedAct::Off,
        StackVerb::On => SharedAct::On,
        StackVerb::Wake => {
            return to_daemon(home, exe, (name, "wake"), true, |conn| {
                starts(conn, home, Verb::Wake, name)
            });
        }
    };
    act(home, exe, name, (does, &Agreed::default())).map(drop)
}

fn to_daemon<T>(
    home: &Path,
    exe: Option<PathBuf>,
    (name, word): (&str, &str),
    twice: bool,
    ask: impl FnMut(&Connection) -> Result<T, Error>,
) -> Result<T, Diagnostic> {
    let exe = exe.ok_or_else(no_program)?;
    ask_daemon(home, exe, crate::ctx::VERSION, twice, ask).map_err(|e| match e {
        Error::Daemon { .. } | Error::Refused(_) | Error::Protocol => daemon_error(&e, None),
        cut => not_known(name, word, &cut),
    })
}

fn no_program() -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        "could not find this doze program to start the daemon with",
    )
}

/// The connection was cut before the answer came.
fn not_known(name: &str, word: &str, cut: &Error) -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!("it is not known whether {word} of {name} was done: {cut}"),
    )
    .note(match word {
        "reset" => {
            "look into it before you try again: reset deletes what is in it by then".to_owned()
        }
        _ => format!("shared.{name} in the list says how it is now"),
    })
    .fix("doze containers -a")
}

/// What the data of `names` is and where. It starts the daemon when none runs, as for a reset.
pub(crate) fn data(
    home: &Path,
    exe: Option<PathBuf>,
    names: &[String],
) -> Result<Vec<doze_control::DataView>, Diagnostic> {
    let exe = exe.ok_or_else(no_program)?;
    let request = doze_control::Request::data(names);
    ask_daemon(home, exe, crate::ctx::VERSION, true, |conn| {
        conn.call(request.clone())
    })
    .map(|r| r.data)
    .map_err(|e| crate::cmd::backup::refused(&e))
}

/// What a reset of one would delete and leave. It starts the daemon when none runs: only that one can look.
pub(crate) fn reset_plan(
    home: &Path,
    exe: Option<PathBuf>,
    name: &str,
) -> Result<doze_display::Reset, Diagnostic> {
    let exe = exe.ok_or_else(no_program)?;
    ask_daemon(home, exe, crate::ctx::VERSION, true, |conn| {
        conn.reset_plan(name)
    })
    .map(|plan| plan.words())
    .map_err(|e| daemon_error(&e, None))
}

/// `agreed`: what a person said yes to. Nothing else is deleted with its data, and no other project is let go of.
fn ask(conn: &Connection, name: &str, act: SharedAct, agreed: &Agreed) -> Result<String, Error> {
    let done = match act {
        SharedAct::Sleep => conn.run_verb(Verb::Sleep, name),
        SharedAct::Restart => conn.run_verb(Verb::Restart, name),
        SharedAct::Off => conn.run_verb(Verb::Off, name),
        SharedAct::On => conn.run_verb(Verb::On, name),
        SharedAct::Reset => conn.reset(name, Some(agreed.loses.clone())).map(drop),
        // It alone knows whether it had volumes, which stay.
        SharedAct::Remove => {
            return conn.remove_and_let_go(name, None, agreed.lets_go.clone());
        }
        SharedAct::Delete => {
            let (loses, lets_go) = (agreed.loses.clone(), agreed.lets_go.clone());
            conn.remove_and_let_go(name, Some(loses), lets_go).map(drop)
        }
    };
    done.map(|()| String::new())
}

/// Where its containers' lines are kept, for when it is not running.
pub(crate) fn logs(home: &Path) -> PathBuf {
    doze_logstore::dir_of(doze_projects::shared::key(home).dir())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn view(name: &str, shared: &str) -> InstanceView {
        InstanceView {
            name: name.into(),
            shared: shared.into(),
            ..InstanceView::default()
        }
    }

    /// That daemon takes the connection and says nothing: nobody brings it back.
    #[cfg(unix)]
    #[test]
    fn a_frozen_daemon_is_said_not_to_answer_with_the_way_out() {
        let home = tempfile::tempdir_in("/tmp").unwrap();
        let key = doze_projects::shared::key(home.path());
        std::fs::create_dir_all(key.run_dir()).unwrap();
        std::fs::write(key.pid_file(), std::process::id().to_string()).unwrap();
        let _frozen = std::os::unix::net::UnixListener::bind(key.socket()).unwrap();
        let mut views = [view("db", "postgres-18")];
        let said = fold(home.path(), &mut views, true).unwrap();
        let pid = format!("(pid {})", std::process::id());
        let [db] = &views;
        assert_eq!(db.state, "unknown");
        let row = db.last_error.lines().next().unwrap();
        assert!(
            row.contains("does not answer") && row.contains(&pid),
            "{row}"
        );
        assert!(
            said.contains("kill -9") && !said.contains("doze down"),
            "{said}"
        );
        let why = asked(home.path()).unwrap_err();
        assert!(why.message.contains("does not answer"), "{}", why.message);
    }

    /// A wake and a restart of one whose image takes twice as long to come as an answer may.
    #[cfg(unix)]
    #[test]
    fn a_start_is_waited_for_while_its_image_comes() {
        use doze_control::fixture::{FixtureDaemon, Script, temp_socket};
        for (coming, verb) in [
            (true, Verb::Wake),
            (true, Verb::Restart),
            (false, Verb::Wake),
        ] {
            let mut script = Script {
                verb_delay: std::time::Duration::from_millis(3600),
                at_once: true,
                ..Script::default()
            };
            let pulling = coming.then(doze_control::PullingView::default);
            script.status.instances = vec![InstanceView {
                pulling,
                ..view("db", "")
            }];
            let daemon = FixtureDaemon::start(&temp_socket("starts"), script).unwrap();
            let within = Some(std::time::Duration::from_millis(1800));
            let conn = daemon.client().with_timeout(within).dial().unwrap();
            let done = starts(&conn, Path::new(""), verb, "db");
            assert_eq!(done.is_ok(), coming, "{verb:?}: {done:?}");
        }
    }

    #[test]
    fn one_project_does_not_stop_it_for_the_others() {
        let views = [view("api", ""), view("db", "postgres-18")];
        let names = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert!(not_for_one(&views, &names(&["api"]), SharedAct::Reset).is_ok());
        for (act, fix) in [
            (SharedAct::Sleep, "doze containers sleep postgres-18"),
            (SharedAct::Restart, "doze containers restart postgres-18"),
            (SharedAct::Off, "doze containers off postgres-18"),
            (SharedAct::On, "doze containers on postgres-18"),
            (SharedAct::Reset, "doze containers reset postgres-18"),
        ] {
            let d = not_for_one(&views, &names(&["api", "db"]), act).unwrap_err();
            assert_eq!(d.fix.as_deref(), Some(fix));
            assert!(
                d.message
                    .starts_with("db is the shared container postgres-18")
            );
        }
        assert!(no_pin(&views, &names(&["db"])).is_err());
        assert!(no_pin(&views, &names(&["api"])).is_ok());
    }

    #[test]
    fn one_that_was_put_down_reads_asleep_and_one_that_ended_by_itself_does_not() {
        use doze_containers_view::{container as said, ending};
        let v = InstanceView {
            address: "127.0.0.1:28918".into(),
            state: "reaped".into(),
            ..view("postgres-18", "")
        };
        let made: doze_containers_client::control::ContainerView = serde_json::from_value(serde_json::json!({
            "id": "", "name": "shared.postgres-18", "image": "postgres:18", "created_ms": 0, "phase": "exited",
            "image_digest": format!("sha256:{}", "0".repeat(64)), "exit_code": 0, "stopped_by": "doze",
            "request": {}, "sleep": {"rule": "never"}
        }))
        .unwrap();
        let mut c = Container::from(made);
        c.told = told(&c, &v, false);
        assert_eq!(
            (said::state(&c), said::docker_state(c.phase)),
            ("asleep", "exited")
        );
        assert_eq!(c.told.port, None, "nobody serves it now");
        assert_eq!(told(&c, &v, true).port, Some(28918));
        c.stopped_by = None;
        c.exit_code = Some(1);
        c.told = told(&c, &v, false);
        assert_eq!(ending::state(&c), "exited (1)");
    }

    #[test]
    fn projects_of_one_name_are_told_apart_by_their_folder() {
        let p = |name: &str, dir: &str| ShareProject {
            name: name.into(),
            dir: dir.into(),
        };
        assert_eq!(
            projects(&[p("api", "/a"), p("shop", "/s"), p("api", "/b")]),
            ["api (/a)", "shop", "api (/b)"]
        );
    }

    #[test]
    fn with_its_daemon_down_a_stopped_stack_reads_as_its_file_has_it() {
        let home = std::env::temp_dir().join(format!("dz-no-shared-{}", std::process::id()));
        let mut views = [view("db", "postgres-18")];
        fold(&home, &mut views, false);
        assert_eq!(views[0].state, "");
        fold(&home, &mut views, true);
        assert_eq!(
            views[0].state,
            doze_display::STOPPED,
            "nobody brings it back"
        );
        assert_eq!(all(&home).unwrap(), []);
    }
}
