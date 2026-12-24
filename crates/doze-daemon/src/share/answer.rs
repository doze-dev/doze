//! The `share.` ops of the control socket: what a project's daemon asks about the containers it shares.

use super::host::{Host, No, joined, would_join};
use super::judge::Wanted;
use super::shares::Connected;
use super::{Shares, project, words};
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

/// The project whose stream `req` opens, connected until what this answers is dropped.
pub(crate) fn connected(d: &Daemon, req: &Request) -> Option<Connected> {
    let shares = d.inner.shares.as_ref()?;
    let watches = req.topics.iter().any(|t| t == "instances");
    let project = req.share.as_ref().filter(|_| watches)?;
    let project = project::who(&project.project).ok()?;
    Some(shares.connected(&project))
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
    let wanted = wanted(&project, &ask.name, settings, ask.change)?;
    if ask.check {
        would_join(d, host, shares, &wanted)
            .await
            .map_err(|no| refused(no, &wanted))?;
        return Ok(told(d, shares, ask));
    }
    joined(d, host, shares, &wanted)
        .await
        .map_err(|no| refused(no, &wanted))?;
    if op == Op::ShareReady {
        return awake(d, shares, ask, &wanted.project).await;
    }
    Ok(told(d, shares, ask))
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
    change: bool,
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
fn told(d: &Daemon, shares: &Shares, ask: &ShareAsk) -> ShareView {
    ShareView {
        address: address(d, &ask.name, ask),
        data: shares.data(&ask.name),
        differs: None,
    }
}

/// The container awake and ready, and connections going through to it.
async fn awake(
    d: &Daemon,
    shares: &Shares,
    ask: &ShareAsk,
    project: &ShareProject,
) -> Result<ShareView, Refused> {
    let name = &ask.name;
    if d.engine().get(name).is_some_and(|i| i.off) {
        return Err(Refused::new(words::off(name), fault::OFF));
    }
    aligned(d, name).await;
    let cause = Cause::Dependency(project.name.clone());
    if let Err(e) = d.engine().wake(name, cause).await {
        let (why, code) = match &e {
            Error::Off(_) => (words::off(name), fault::OFF),
            // It runs on, and may be ready in a while: asked again, it answers.
            Error::Timeout(_) => (words::not_ready(name, &e.to_string()), fault::STARTING),
            _ => (words::not_ready(name, &e.to_string()), code(&e)),
        };
        return Err(Refused::new(why, code));
    }
    let _awake = d.engine().hold(name);
    let limits = shares.0.limits;
    let gates = shares.gates();
    let opens = async {
        loop {
            gates.opened(name).await;
            // Told while it is open, and not of data that is new again since.
            let turn = gates.turn(name);
            let told = told(d, shares, ask);
            if gates.is_open(name) && gates.turn(name) == turn {
                return told;
            }
        }
    };
    tokio::time::timeout(limits.answer + limits.start + SLACK, opens)
        .await
        .map_err(|_| Refused::new(shares.why_shut(name), fault::STARTING))
}

/// Where the container is reached by the project that asks: its name, or, for one with names off, the loopback address
/// it also listens on when it has one.
fn address(d: &Daemon, name: &str, ask: &ShareAsk) -> String {
    let Some(l) = d.label(name) else {
        return String::new();
    };
    if ask.no_names && !l.localhost.is_empty() {
        return l.localhost;
    }
    doze_control::address::address(&l.domain, &l.endpoint)
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
