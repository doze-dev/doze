//! An address where another program answers is never said: a migration that is given it writes into that program's data.
//! This daemon is the one that knows, for it holds the listener or does not:
//!
//! | The instance                                    | Its address                                                  |
//! |-------------------------------------------------|--------------------------------------------------------------|
//! | doze listens for it                             | said                                                         |
//! | doze should, and something else has the address | not said, with who has it (`Engine::unreachable`, every view) |
//! | listens itself (`direct`, a supervised module)  | said, unless it does not run and somebody listens there now  |
//! | is a shared container                           | as its own daemon says (`doze_control::shared`)              |
//!
//! `reach` is asked by who is about to use one, so what could not be had is tried again first: the program that was in the
//! way is often gone.

use crate::Daemon;
use doze_control::{InstanceView, OutputView, Response};

/// The `reach` op.
pub(crate) async fn reach(d: &Daemon) -> Response {
    crate::reopen::taken(d).await;
    let mut said = crate::unary::status(d).await;
    let asks: Vec<(usize, u16)> = (said.instances.iter().enumerate())
        .filter_map(|(n, v)| Some((n, on_its_own(d, v)?)))
        .collect();
    for (n, port) in asks {
        let of = d.clone();
        let who = d.heavy(move || crate::held::who(&of, port)).await;
        if let (Ok(Some(who)), Some(v)) = (who, said.instances.get_mut(n)) {
            let why = format!("{} is held by {who}", v.endpoint);
            v.nowhere(&why);
        }
    }
    said
}

/// The port of 127.0.0.1 that `v` listens at itself, when it does not run: whoever is there now is somebody else.
fn on_its_own(d: &Daemon, v: &InstanceView) -> Option<u16> {
    let live = d.inner.live.as_ref()?;
    let fronted = live.front().endpoint(&v.name).is_some();
    if fronted || !v.unreachable.is_empty() || !v.shared.is_empty() {
        return None;
    }
    // One that is switched off has none in a client's variables; one that runs has it.
    if v.paused || matches!(v.state.as_str(), "active" | "idle" | "booting") {
        return None;
    }
    let (host, port) = v.endpoint.rsplit_once(':')?;
    let here = host == "localhost" || host == doze_bind::LOOPBACK.to_string();
    port.parse().ok().filter(|_| here)
}

/// The `outputs` op: an output with an address that is not said has no value either.
pub(crate) async fn outputs(d: &Daemon) -> Response {
    let mut outputs = d.outputs();
    if !outputs.is_empty() {
        let said = reach(d).await;
        let labels = d.labels();
        for v in said.instances.iter().filter(|v| !v.unreachable.is_empty()) {
            let at = labels.get(&v.name).map(|l| l.endpoint.clone());
            let its = outputs
                .iter_mut()
                .filter(|o| has(o, &v.name, at.as_deref()));
            for o in its {
                o.value.clear();
                o.unreachable.clone_from(&v.unreachable);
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
