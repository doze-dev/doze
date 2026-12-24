//! The `share.` ops of the control socket: another stack's daemon asks for its part of a container of this one.

use super::Parts;
use super::words;
use crate::Daemon;
use crate::unary::{aligned, code, failed, paused};
use doze_control::{Op, Response, ShareAsk, ShareView, fault};
use doze_engine::{Cause, Error};

/// What a request that is refused is told: the sentence, and its kind.
struct Refused {
    why: String,
    code: &'static str,
}

/// With no kind of its own.
impl From<String> for Refused {
    fn from(why: String) -> Refused {
        Refused { why, code: "" }
    }
}

pub(crate) async fn answer(d: &Daemon, op: Op, ask: Option<&ShareAsk>) -> Response {
    let done = match (ask, &d.inner.parts) {
        (None, _) => Err(Refused {
            why: format!("{} needs to be told who asks (share)", op.as_str()),
            code: fault::USAGE,
        }),
        (Some(_), None) => Err(Refused {
            why: "this stack shares nothing: only the shared stack's containers have parts".into(),
            code: fault::USAGE,
        }),
        (Some(ask), Some(parts)) => asked(d, parts, op, ask).await,
    };
    match done {
        Ok(share) => Response {
            ok: true,
            share: Some(share),
            ..Response::default()
        },
        Err(r) => failed(&r.why, r.code),
    }
}

async fn asked(d: &Daemon, parts: &Parts, op: Op, ask: &ShareAsk) -> Result<ShareView, Refused> {
    let Some(name) = parts.of_image(&ask.image) else {
        return Err(Refused {
            why: parts.not_declared(&ask.image),
            code: fault::NOT_FOUND,
        });
    };
    let name = name.as_str();
    let address = address(d, name, ask);
    let who = (ask.stack.clone(), ask.dir.clone());
    if op == Op::ShareReset {
        parts.may_reset(name, who).await?;
        awake(d, name, ask).await?;
        let _awake = d.engine().hold(name);
        parts.reset(name, &ask.stack, ask.forget).await?;
        if ask.forget {
            return Ok(ShareView {
                address,
                ..ShareView::default()
            });
        }
    }
    // Joined, and the answer to the join, whatever the container does.
    let who = (ask.stack.clone(), ask.dir.clone());
    let mut told = parts.join(name, who.clone(), address.clone()).await?;
    if op == Op::ShareReady {
        let since = parts.since(name, &ask.stack);
        awake(d, name, ask).await?;
        let _awake = d.engine().hold(name);
        told = parts.make(name, who, address, since).await?;
    }
    Ok(told)
}

/// The container awake and ready, for the stack that asks.
async fn awake(d: &Daemon, name: &str, ask: &ShareAsk) -> Result<(), Refused> {
    let off = |why: String| Refused {
        why,
        code: fault::OFF,
    };
    if paused(d, name) {
        return Err(off(words::disabled(name)));
    }
    if d.engine().get(name).is_some_and(|i| i.off) {
        return Err(off(words::off(name)));
    }
    aligned(d, name).await;
    let woken = d
        .engine()
        .wake(name, Cause::Dependency(ask.stack.clone()))
        .await;
    woken.map(drop).map_err(|e| Refused {
        why: format!("the shared {name}: {e}"),
        code: match e {
            Error::Off(_) => fault::OFF,
            // It runs on, and may be ready in a while: asked again, it answers.
            Error::Timeout(_) => fault::STARTING,
            _ => code(&e),
        },
    })
}

/// Where the container is reached by the stack that asks: its name, or, for one with names off, the loopback address it
/// also listens on when it has one.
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
pub(super) mod tests;
