//! An address where another program answers is never said: a migration that is given it writes into that program's data.
//! This daemon is the one that knows, for it holds the listener or does not:
//!
//! | The instance                                    | Its address                                                  |
//! |-------------------------------------------------|--------------------------------------------------------------|
//! | doze listens for it                             | said                                                         |
//! | doze should, and something else has the address | not said, with who has it (`Engine::unreachable`, every view) |
//! | listens itself (`direct`, a supervised module)  | said, unless it does not run and somebody listens there now  |
//! | is switched off (`enabled = false`)             | said, unless somebody listens there now                       |
//! | is a shared container                           | as its own daemon says (`doze_control::shared`)              |
//!
//! `reach` is asked by who is about to use one, and [`tell`] answers each start that is told one, so what could not be had is
//! tried again first: the program that was in the way is often gone. No start is refused for a `direct` app: the person who
//! runs it by hand has it at its address, and the start is given that.

use crate::{Daemon, Labels};
use doze_control::{OutputView, Response};
use std::collections::BTreeMap;

/// The `reach` op.
pub(crate) async fn reach(d: &Daemon) -> Response {
    crate::reopen::taken(d).await;
    let mut said = crate::unary::status(d).await;
    let labels = d.labels();
    for v in &mut said.instances {
        // No command says anything of one that is switched off; whoever reads its address elsewhere asks for that.
        if !v.paused
            && v.unreachable.is_empty()
            && let Some(why) = strangers(d, &labels, &v.name).await
        {
            v.nowhere(&why);
        }
    }
    said
}

/// Has the engine of `d` ask, for each start, about the addresses that it is told.
pub(crate) fn tell(d: &Daemon) {
    let (of, limits) = (std::sync::Arc::downgrade(&d.inner), d.limits);
    d.engine()
        .ask_who_is_there(std::sync::Arc::new(move |name| {
            let d = of.upgrade().map(|inner| Daemon { inner, limits });
            Box::pin(async move { taken(&d?, &name).await })
        }));
}

/// Who has the address of `name`, after another try at having it.
async fn taken(d: &Daemon, name: &str) -> Option<String> {
    if d.engine().unreachable(name).is_some() {
        crate::reopen::taken(d).await;
        if let Some(why) = d.engine().unreachable(name) {
            return Some(why.lines().next().unwrap_or_default().to_owned());
        }
    }
    let labels = d.labels();
    let why = strangers(d, &labels, name).await?;
    if labels.get(name).is_some_and(|l| l.direct_app) {
        crate::say::say(format_args!("doze does not run {name} now: {why}"));
        return None;
    }
    Some(why)
}

/// The same of one that doze does not listen for: who is there now.
async fn strangers(d: &Daemon, labels: &BTreeMap<String, Labels>, name: &str) -> Option<String> {
    let l = labels.get(name)?;
    let port = on_its_own(d, labels, name)?;
    // doze would listen at `::1` too for one that is switched off, and a client may try that first.
    let six = l.paused || l.endpoint.starts_with("localhost:");
    let of = d.clone();
    let who = d.heavy(move || crate::held::who(&of, port, six)).await;
    Some(format!("{} is held by {}", l.endpoint, who.ok()??))
}

/// The port of 127.0.0.1 that `name` would listen at itself, when it does not run: whoever is there now is somebody else.
fn on_its_own(d: &Daemon, labels: &BTreeMap<String, Labels>, name: &str) -> Option<u16> {
    let l = labels.get(name)?;
    let fronted = (d.inner.live.as_ref()?).front().endpoint(name).is_some();
    let runs = || {
        d.engine()
            .get(name)
            .is_some_and(|i| i.state.running() || i.state == doze_engine::State::Booting)
    };
    // Another block of doze.hcl may have the port while this one is switched off: then it is no stranger who is there.
    let anothers = || {
        let mut others = labels.iter().filter(|(n, o)| *n != name && !o.paused);
        others.any(|(_, o)| o.endpoint == l.endpoint)
    };
    if fronted || d.inner.uses.contains_key(name) || runs() || (l.paused && anothers()) {
        return None;
    }
    here(&l.endpoint)
}

/// The port of `endpoint` when that is on this machine's loopback.
fn here(endpoint: &str) -> Option<u16> {
    let (host, port) = endpoint.rsplit_once(':')?;
    let here = host == "localhost" || host == doze_bind::LOOPBACK.to_string();
    port.parse().ok().filter(|_| here)
}

/// Of `all` (a name, its address), those at whose address a program listens now, with who; for a stack that no daemon runs
/// and that left nothing at them, so whoever it is is somebody else. It blocks.
#[must_use]
pub fn who_is_there(stack: &str, all: Vec<(String, String)>) -> BTreeMap<String, String> {
    std::thread::scope(|s| {
        let asked: Vec<_> = all
            .into_iter()
            .filter_map(|(name, at)| Some((here(&at)?, name, at)))
            .map(|(port, name, at)| {
                s.spawn(move || {
                    let who = crate::held::who_else((port, true), None, stack)?;
                    Some((name, format!("{at} is held by {who}")))
                })
            })
            .collect();
        let said = asked.into_iter().filter_map(|a| a.join().ok().flatten());
        said.collect()
    })
}

/// The `outputs` op: an output with an address that is not said has no value either.
pub(crate) async fn outputs(d: &Daemon) -> Response {
    let mut outputs = d.outputs();
    if !outputs.is_empty() {
        let said = reach(d).await;
        let labels = d.labels();
        let known = said.instances.into_iter();
        let mut away: BTreeMap<String, String> = known
            .filter(|v| !v.unreachable.is_empty())
            .map(|v| (v.name, v.unreachable))
            .collect();
        for (name, l) in labels.iter().filter(|(_, l)| l.paused) {
            let read = outputs.iter().any(|o| has(o, name, Some(&l.endpoint)));
            if read && let Some(why) = strangers(d, &labels, name).await {
                away.insert(name.clone(), why);
            }
        }
        for (name, why) in away {
            let at = labels.get(&name).map(|l| l.endpoint.as_str());
            for o in outputs.iter_mut().filter(|o| has(o, &name, at)) {
                o.value.clear();
                o.unreachable.clone_from(&why);
            }
        }
    }
    Response {
        ok: true,
        outputs,
        ..Response::default()
    }
}

/// Whether `o` tells where `name` is, by what it reads or, through a `locals` value, by the address in it.
fn has(o: &OutputView, name: &str, at: Option<&str>) -> bool {
    let at = at.filter(|a| !a.is_empty());
    o.unreachable.is_empty()
        && (o.reads.iter().any(|r| r == name) || at.is_some_and(|a| o.value.contains(a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_has_an_address_by_what_it_reads_or_what_is_in_it() {
        let o = |reads: &[&str], value: &str| OutputView {
            reads: reads.iter().map(|r| (*r).to_owned()).collect(),
            value: value.into(),
            ..OutputView::default()
        };
        let at = Some("127.0.0.1:5432");
        for (out, want) in [
            (o(&["db"], "5432"), true),
            (o(&[], "postgres://app@127.0.0.1:5432/app"), true),
            (o(&["web"], "http://127.0.0.1:3000"), false),
            (o(&[], ""), false),
        ] {
            assert_eq!(has(&out, "db", at), want, "{out:?}");
        }
        assert!(!has(&o(&[], "x"), "db", Some("")));
    }
}
