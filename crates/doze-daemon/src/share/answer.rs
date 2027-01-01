//! The `share.` ops of the control socket: what a project's daemon asks about the containers it shares.

use super::host::{Host, No, joined, would_join};
use super::judge::{Agreed, Wanted};
use super::reached::At;
use super::recalled::Recalled;
use super::shares::Connected;
use super::{Shares, login, project, reached, words};
use crate::Daemon;
use crate::unary::{aligned, code, failed};
use doze_config::SharedSettings;
use doze_config::shared_settings::{NOT_A_NAME, valid_name};
use doze_control::{Op, Request, Response, ShareAsk, ShareProject, ShareView, fault};
use doze_engine::{Cause, Error};
use std::time::Duration;

/// How much longer than the gate may be shut a `share.ready` waits.
const SLACK: Duration = Duration::from_secs(5);

/// What a request that is refused is told: the sentence, its kind, and what comes with it.
pub(super) struct Refused {
    pub(super) why: String,
    pub(super) code: &'static str,
    pub(super) share: Option<Box<ShareView>>,
}

impl Refused {
    fn new(why: impl Into<String>, code: &'static str) -> Refused {
        Refused {
            why: why.into(),
            code,
            share: None,
        }
    }
}

/// With no kind of its own.
impl From<String> for Refused {
    fn from(why: String) -> Refused {
        Refused::new(why, "")
    }
}

impl From<Refused> for Response {
    fn from(r: Refused) -> Response {
        Response {
            share: r.share.map(|s| *s),
            ..failed(&r.why, r.code)
        }
    }
}

/// This daemon is about to end, and takes nobody in any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ending;

impl std::fmt::Display for Ending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(super::LEAVING)
    }
}

/// The project whose stream `req` opens, connected until what this answers is dropped; `None`: it says none, as the
/// app and the CLI do.
///
/// # Errors
/// [`Ending`]: the project asks the next daemon.
pub(crate) fn connected(d: &Daemon, req: &Request) -> Result<Option<Connected>, Ending> {
    let watches = req.topics.iter().any(|t| t == "instances");
    let ask = req.share.as_ref().filter(|_| watches);
    let project = ask.and_then(|a| project::who(&a.project).ok());
    let (Some(shares), Some(project)) = (&d.inner.shares, project) else {
        return Ok(None);
    };
    // Counted while it is inside, so the daemon never ends between the two.
    let _inside = d.inner.door.enter().ok_or(Ending)?;
    Ok(Some(shares.connected(&project)))
}

pub(crate) async fn answer(d: &Daemon, op: Op, ask: Option<&ShareAsk>) -> Response {
    let sharing = d.inner.shares.as_ref().zip(d.inner.host.as_ref());
    let done = match (ask, sharing) {
        (None, _) => Err(Refused::new(
            format!("{} needs to be told who asks (share)", op.as_str()),
            fault::USAGE,
        )),
        (Some(_), None) => Err(Refused::new(
            "this daemon shares nothing: only doze's own for the shared containers does",
            fault::USAGE,
        )),
        (Some(ask), Some((shares, host))) => asked(d, host, shares, op, ask).await,
    };
    match done {
        Ok(share) => Response {
            ok: true,
            share: Some(share),
            ..Response::default()
        },
        Err(refused) => refused.into(),
    }
}

async fn asked(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    op: Op,
    ask: &ShareAsk,
) -> Result<ShareView, Refused> {
    let usage = |why| Refused::new(why, fault::USAGE);
    let project = project::who(&ask.project).map_err(usage)?;
    if op == Op::ShareKeep {
        shares.keep(project, ask.names.clone()).await?;
        return Ok(ShareView::default());
    }
    if op == Op::ShareQuiet {
        named(&ask.name)?;
        let (name, data) = (ask.name.clone(), ask.data.clone());
        shares.quiet(project, name, data).await?;
        return Ok(ShareView::default());
    }
    let settings = match &ask.settings {
        serde_json::Value::Null => None,
        said => Some(settings(said).map_err(usage)?),
    };
    let wanted = Wanted {
        recalled: reached::recalled(d, ask),
        ..wanted(
            &project,
            &ask.name,
            settings,
            Agreed::of(ask.change, ask.agreed.as_ref()),
        )?
    };
    if !ask.check && login::makes_room(d, ask.opens_engine) {
        return Err(Refused::new(super::LEAVING, fault::LEAVING));
    }
    // A project that only looks whether it is there again, by itself, is no reason to look up who is in the way.
    if op == Op::ShareReady || wanted.settings.is_some() {
        host.asked_for(&ask.name);
    }
    if ask.check {
        let unseen = would_join(d, host, shares, &wanted)
            .await
            .map_err(|no| refused(no, &wanted))?;
        let (at, new_port) = reached::would_be(d, shares, ask, &wanted.project).await?;
        return Ok(ShareView {
            new_port,
            unseen,
            ..told(shares, ask, at)
        });
    }
    joined(d, host, shares, &wanted)
        .await
        .map_err(|no| refused(no, &wanted))?;
    let at = reached::by(d, host, shares, ask, &wanted.project).await?;
    if op == Op::ShareReady {
        return awake(d, shares, ask, &wanted.project, at).await;
    }
    Ok(told(shares, ask, at))
}

fn named(name: &str) -> Result<(), Refused> {
    if valid_name(name) {
        return Ok(());
    }
    let why = format!("{name:?} is {NOT_A_NAME}");
    Err(Refused::new(why, fault::USAGE))
}

/// What is asked, when it can be: by the one who `project` says it is, for a name and settings there can be.
pub(super) fn wanted(
    project: &ShareProject,
    name: &str,
    settings: Option<SharedSettings>,
    change: Agreed,
) -> Result<Wanted, Refused> {
    let usage = |why| Refused::new(why, fault::USAGE);
    named(name)?;
    if let Some(s) = &settings {
        s.check().map_err(usage)?;
    }
    Ok(Wanted {
        name: name.to_owned(),
        settings,
        project: project::who(project).map_err(usage)?,
        change,
        unseen: Vec::new(),
        recalled: Recalled::default(),
    })
}

/// The settings as the wire has them. What cannot be read is not quoted: it may be a value of `env`.
fn settings(said: &serde_json::Value) -> Result<SharedSettings, String> {
    serde_json::from_value(said.clone()).map_err(|_| {
        "its settings cannot be read: this project's doze and the one that runs the shared containers do not agree on what they are".into()
    })
}

pub(super) fn refused(no: No, w: &Wanted) -> Refused {
    match no {
        No::Why(why) => why.into(),
        No::NotAUser(why) => Refused::new(why, fault::NOT_A_USER),
        No::Differs(differs) => Refused {
            why: words::differs(&w.name, &differs, &w.project),
            code: fault::DIFFERS,
            share: Some(Box::new(ShareView {
                differs: Some(differs),
                ..ShareView::default()
            })),
        },
    }
}

/// Where the container is, and which data it has.
fn told(shares: &Shares, ask: &ShareAsk, at: At) -> ShareView {
    ShareView {
        second: reached::is_name(&at.address),
        address: at.address,
        ports: at.ports,
        data: shares.data(&ask.name),
        ..ShareView::default()
    }
}

/// It is not turned off. A reset turns it off for as long as it lasts, and is waited for.
async fn not_off(d: &Daemon, name: &str) -> Result<(), Refused> {
    let off = || d.engine().get(name).is_some_and(|i| i.off);
    if off()
        && let Some(host) = &d.inner.host
    {
        drop(host.turn(name).await);
    }
    while off() && crate::hold::over(d, name).await {}
    if !off() {
        return Ok(());
    }
    if let Some(why) = crate::hold::kept(d, name) {
        return Err(Refused::new(words::not_ready(name, &why), ""));
    }
    // One that a reset left half done is no person's off, and is not turned on.
    Err(match crate::admin::half_reset(d, name) {
        Some(why) => Refused::new(words::not_ready(name, &words::in_its_words(name, &why)), ""),
        None => Refused::new(words::off(name), fault::OFF),
    })
}

/// Why `name` is not started before a person has said what becomes of its data, with the ways out. The engine's word between
/// two tries has none of them, and names a command that would only be refused again.
async fn cut_off(d: &Daemon, name: &str) -> Option<String> {
    let c = d.container(name)?;
    let noted = doze_os::task::apart("look", move || c.noted_unfinished()).await;
    noted.ok().flatten().map(|u| u.refusal())
}

/// Why `name` did not start, as its engine `said` it or for it was `cut` off, with the commands that help from any folder.
fn not_started(name: &str, said: &str, cut: Option<String>) -> String {
    let why = cut.unwrap_or_else(|| words::in_its_words(name, said));
    words::not_ready(name, &why)
}

/// The container awake and ready, and connections going through to it.
async fn awake(
    d: &Daemon,
    shares: &Shares,
    ask: &ShareAsk,
    project: &ShareProject,
    at: At,
) -> Result<ShareView, Refused> {
    let name = &ask.name;
    not_off(d, name).await?;
    aligned(d, name).await;
    let cause = Cause::Dependency(project.name.clone());
    let mut woken = d.engine().wake(name, cause.clone()).await;
    if matches!(woken, Err(Error::Off(_))) {
        // A reset came between.
        not_off(d, name).await?;
        woken = d.engine().wake(name, cause).await;
    }
    if let Err(e) = woken {
        let (why, code) = match &e {
            Error::Off(_) => (words::off(name), fault::OFF),
            // It runs on, and may be ready in a while: asked again, it answers.
            Error::Timeout(_) => (words::not_ready(name, &e.to_string()), fault::STARTING),
            _ => {
                let cut = cut_off(d, name).await;
                (not_started(name, &e.to_string(), cut), code(&e))
            }
        };
        return Err(Refused::new(why, code));
    }
    let _awake = d.engine().hold(name);
    if let Some(c) = d.container(name).filter(|c| c.why_at_work().is_some()) {
        // Whoever asks waits for that to be over, and asks again.
        let _ = doze_os::task::apart("look", move || c.looks_now()).await;
    }
    let limits = shares.0.limits;
    let gates = shares.gates();
    let opens = async {
        loop {
            gates.opened(name).await;
            // Told while it is open, and not of data that is new again since.
            let turn = gates.turn(name);
            let at_work = d.container(name).and_then(|c| c.why_at_work());
            let told = ShareView {
                at_work: at_work.unwrap_or_default(),
                ..told(shares, ask, at.clone())
            };
            if gates.is_open(name) && gates.turn(name) == turn {
                return told;
            }
        }
    };
    tokio::time::timeout(limits.answer + limits.start + SLACK, opens)
        .await
        .map_err(|_| Refused::new(shares.why_shut(name), fault::STARTING))
}

#[cfg(all(test, unix))]
#[path = "answer_tests.rs"]
mod tests;
