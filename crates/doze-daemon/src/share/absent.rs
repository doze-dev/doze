//! A container of the record that is not here: its port is another program's, or its settings cannot be read. Everybody sees it
//! all the same, with why, among those that run; a verb that would start it tries again at once; and it comes back by
//! itself once it can (`host.rs`).

use super::host::{Host, bring};
use super::shares::Shares;
use super::store::Shared;
use super::words;
use crate::Daemon;
use crate::unary::failed;
use doze_config::model::ContainerPort;
use doze_control::{InstanceView, Op, PortView, Response, fault};
use doze_fs::fs::Fs;
use std::collections::BTreeMap;

/// Why one is not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Absent {
    pub(super) why: String,
    /// It is tried again by itself: waiting may help.
    pub(super) again: bool,
}

impl<F: Fs> Shares<F> {
    /// `name` is not here because of this; `None`: it is, or is on the record no more.
    pub(super) fn absent(&self, name: &str, now: Option<Absent>) {
        let moved = self.0.absent.send_if_modified(|all| {
            if all.get(name) == now.as_ref() {
                return false;
            }
            match now {
                Some(absent) => all.insert(name.to_owned(), absent),
                None => all.remove(name),
            };
            true
        });
        if moved {
            self.nudge();
        }
    }

    /// Whether the settings of `name` on the record can be read.
    pub(super) fn readable(&self, name: &str) -> bool {
        self.of(name, |s| s.settings.read().is_ok())
            .unwrap_or_default()
    }

    /// The containers of the record that are not here, as everybody sees them. `named`: names are on.
    pub(crate) fn absent_views(&self, named: bool) -> Vec<InstanceView> {
        let absent: BTreeMap<String, Absent> = self.0.absent.borrow().clone();
        let view = |(name, absent): (String, Absent)| {
            self.of(&name, |s| InstanceView {
                state: doze_engine::state::State::Failed.as_str().into(),
                last_error: words::not_here(&name, &absent.why),
                ..row(&name, s, named)
            })
        };
        absent.into_iter().filter_map(view).collect()
    }
}

/// One as the record alone has it, where its projects were told it is. `named`: names are on.
pub(super) fn row(name: &str, s: &Shared, named: bool) -> InstanceView {
    let at = |port: Option<u16>| {
        port.map(|p| format!("{}:{p}", doze_bind::LOOPBACK))
            .unwrap_or_default()
    };
    let mut v = InstanceView {
        name: name.to_owned(),
        kind: "container".into(),
        engine: doze_config::container::CONTAINER_ENGINE.into(),
        run: s.settings.image().to_owned(),
        endpoint: at(s.port),
        localhost: at(s.port),
        used_by: s.users(),
        once_used_by: s.once_used(),
        data: s.data.clone(),
        disabled: s.off,
        declared: true,
        ..InstanceView::default()
    };
    if let Some(port) = s.named.filter(|_| named) {
        let own = doze_names::Name::qualified(name, doze_projects::shared::NAME);
        v.endpoint = format!("{}:{port}", own.host);
        v.domain = own.host;
    }
    v.address = doze_control::address::address(&v.domain, &v.endpoint);
    let settings = s.settings.read();
    let ports = settings.as_ref().map(|s| s.ports()).unwrap_or_default();
    v.ports = ports.iter().map(|p| beside(p, s, &v.domain)).collect();
    v
}

/// Port `p` of the one that `s` has, at `domain` when it has a name.
fn beside(p: &ContainerPort, s: &Shared, domain: &str) -> PortView {
    let localhost = s.ports.get(&p.name);
    let localhost = localhost.map(|port| format!("{}:{port}", doze_bind::LOOPBACK));
    let localhost = localhost.unwrap_or_default();
    PortView {
        name: p.name.clone(),
        address: match (domain, s.named_ports.get(&p.name)) {
            ("", _) => localhost.clone(),
            (name, at) => format!("{name}:{}", at.unwrap_or(&p.port)),
        },
        localhost,
        ..PortView::default()
    }
}

/// `op` on `name` when that is not here. `None`: it is, by now, and the verb goes on as on any other.
pub(crate) async fn on_absent(d: &Daemon, op: Op, name: &str) -> Option<Response> {
    let (host, shares) = d.inner.host.as_ref().zip(d.inner.shares.as_ref())?;
    let verb = matches!(
        op,
        Op::Up
            | Op::Boot
            | Op::Wake
            | Op::Restart
            | Op::Down
            | Op::Sleep
            | Op::Off
            | Op::On
            | Op::Reset
            | Op::ResetPlan
    );
    if !verb || name.is_empty() || d.engine().get(name).is_some() {
        return None;
    }
    match act(d, host, shares, op, name).await {
        Ok(true) => None,
        Ok(false) => Some(Response {
            ok: true,
            ..Response::default()
        }),
        Err((why, code)) => Some(failed(&why, code)),
    }
}

/// The container `name` brought here when it is not, for an op on several names (`data`).
pub(crate) async fn bring_named(d: &Daemon, name: &str) -> Result<(), String> {
    match on_absent(d, Op::ResetPlan, name).await {
        Some(no) if !no.error.is_empty() => Err(no.error),
        _ => Ok(()),
    }
}

/// Whether it is here now, so that the verb is still to be done.
async fn act(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    op: Op,
    name: &str,
) -> Result<bool, (String, &'static str)> {
    let _turn = host.turn(name).await;
    host.asked_for(name);
    let plain = |why: String| (why, "");
    if shares.listed(name).await.map_err(plain)?.is_none() {
        return Err((words::unknown(name), fault::NOT_FOUND));
    }
    if matches!(op, Op::Off | Op::On) {
        let off = op == Op::Off;
        shares.keep_off(name, off).await.map_err(plain)?;
        shares.nudge();
        if off {
            return Ok(false);
        }
    }
    let brought = bring(d, host, shares, name).await;
    brought.map_err(|why| plain(words::not_here(name, &why)))?;
    Ok(true)
}

#[cfg(all(test, unix))]
#[path = "absent_tests.rs"]
mod tests;
