//! The `share.` ops of the control socket: a project's daemon asks for its part of the container of an image.

use super::host::{Host, here, joined, unused};
use super::{Parts, words};
use crate::Daemon;
use crate::unary::{aligned, code, failed};
use doze_config::shared_image::SharedImage;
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
    let sharing = d.inner.parts.as_ref().zip(d.inner.host.as_ref());
    let done = match (ask, sharing) {
        (None, _) => Err(Refused {
            why: format!("{} needs to be told who asks (share)", op.as_str()),
            code: fault::USAGE,
        }),
        (Some(_), None) => Err(Refused {
            why: "this daemon shares nothing: only doze's own for the shared containers does"
                .into(),
            code: fault::USAGE,
        }),
        (Some(ask), Some((parts, host))) => asked(d, host, parts, op, ask).await,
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

async fn asked(
    d: &Daemon,
    host: &Host,
    parts: &Parts,
    op: Op,
    ask: &ShareAsk,
) -> Result<ShareView, Refused> {
    let image = SharedImage::read(&ask.image).map_err(|why| Refused {
        why,
        code: fault::USAGE,
    })?;
    let who = (ask.stack.clone(), ask.dir.clone());
    if op == Op::ShareReset {
        let key = parts.key_of(&image).await.map_err(|why| Refused {
            why,
            code: fault::NOT_FOUND,
        })?;
        if let Some(gone) = reset(d, host, parts, (&key, &image), ask).await? {
            return Ok(gone);
        }
    }
    host.maker().has(&image).map_err(|why| Refused {
        why,
        code: fault::NOT_FOUND,
    })?;
    let key = joined(d, host, parts, &image, who.clone()).await?;
    let address = address(d, &key, ask);
    if op == Op::ShareReady {
        let since = parts.since(&key, &ask.stack);
        awake(d, (&key, &image), ask).await?;
        let _awake = d.engine().hold(&key);
        return Ok(parts.make(&key, who, address, since).await?);
    }
    Ok(parts.told(&key, who, address).await?)
}

/// The asker's data deleted, and its part made again. Answered here only when that is let go (`forget`).
async fn reset(
    d: &Daemon,
    host: &Host,
    parts: &Parts,
    (key, image): (&str, &SharedImage),
    ask: &ShareAsk,
) -> Result<Option<ShareView>, Refused> {
    let who = (ask.stack.clone(), ask.dir.clone());
    here(d, host, parts, image, key).await?;
    parts.may_reset(key, who).await?;
    let address = address(d, key, ask);
    awake(d, (key, image), ask).await?;
    {
        let _awake = d.engine().hold(key);
        parts.reset(key, &ask.stack, ask.forget).await?;
    }
    if !ask.forget {
        return Ok(None);
    }
    // Its data is gone, whatever becomes of the container.
    if let Err(why) = unused(d, host, parts, image, key).await {
        crate::say::say(format_args!("the shared {image}: {why}"));
    }
    Ok(Some(ShareView {
        address,
        ..ShareView::default()
    }))
}

/// The container awake and ready, for the stack that asks.
async fn awake(
    d: &Daemon,
    (name, image): (&str, &SharedImage),
    ask: &ShareAsk,
) -> Result<(), Refused> {
    if let Some(why) = d.off_said(name, image) {
        return Err(Refused {
            why,
            code: fault::OFF,
        });
    }
    aligned(d, name).await;
    let woken = d
        .engine()
        .wake(name, Cause::Dependency(ask.stack.clone()))
        .await;
    woken.map(drop).map_err(|e| Refused {
        why: match e {
            Error::Off(_) => words::off(&image.to_string()),
            _ => format!("the shared {image}: {e}"),
        },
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
mod tests;
