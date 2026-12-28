//! No command gives out an address where another program answers, or runs a program that would use one: a migration given
//! another project's database writes into it, and says that all went well. The daemon says which those are
//! (`InstanceView::unreachable`, asked with `reach`); this is how a command refuses.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::stack;
use doze_config::{Config, Kind, Spec};
use doze_control::{Connection, InstanceView, Snapshot};

/// The stack as its daemon says it now to somebody who is about to use an address in it, what is known of its shared
/// containers with it.
pub(crate) fn snapshot(ctx: &Ctx<'_>, conn: &Connection) -> Result<Snapshot, Diagnostic> {
    let mut snap = conn.reached().map_err(|e| stack::daemon_error(&e, None))?;
    crate::shared::fold(&ctx.home, &mut snap.instances, true);
    Ok(snap)
}

/// Why `v` cannot be reached, in a line; `None` when it can.
fn why(v: &InstanceView) -> Option<String> {
    if !v.unreachable.is_empty() {
        return Some(v.unreachable.clone());
    }
    v.unserved
        .then(|| format!("nothing serves the shared container {} now", v.shared))
}

/// An error that names every one of `views` that cannot be reached; nothing when all can.
pub(crate) fn refuse<'v>(views: impl Iterator<Item = &'v InstanceView>) -> Result<(), Diagnostic> {
    let mut away = views.filter_map(|v| Some((v, why(v)?)));
    let Some((first, why)) = away.next() else {
        return Ok(());
    };
    let said = |v: &InstanceView, why: &str| format!("{} is not reachable: {why}", v.name);
    let d = Diagnostic::new(ids::DAEMON_REFUSED, said(first, &why));
    let d = away.fold(d, |d, (v, why)| d.note(said(v, &why)));
    Err(match first.unserved {
        true => d.fix("doze up"),
        false => d.fix(doze_daemon::reopen::FIX),
    })
}

/// Those of `snap` that a program run for the stack may use: with `--env` (`told`) each that has a variable in it, and
/// always each that a person did not turn off.
pub(crate) fn of_a_run(snap: &Snapshot, told: bool) -> impl Iterator<Item = &InstanceView> {
    stack::declared(snap).filter(move |v| !v.disabled || (told && !v.env_var.is_empty()))
}

/// Of `views`, the `direct` apps of `cfg` that somebody else runs: nearly always the person, who has that dev server open
/// in another terminal. Each with the reason. The rest cannot be reached for a reason that a run must stop for.
pub(crate) fn by_hand<'v>(
    cfg: &Config,
    views: impl Iterator<Item = &'v InstanceView>,
) -> (Vec<(&'v str, String)>, Vec<&'v InstanceView>) {
    let is_direct = |v: &InstanceView| {
        let mut its = cfg.instances.iter().filter(|i| i.name == v.name);
        its.any(|i| i.kind == Some(Kind::App) && matches!(&i.spec, Spec::Command(c) if c.direct))
    };
    let (mut hand, mut rest) = (Vec::new(), Vec::new());
    for v in views {
        match why(v) {
            Some(why) if is_direct(v) => hand.push((v.name.as_str(), why)),
            _ => rest.push(v),
        }
    }
    (hand, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(name: &str, unreachable: &str) -> InstanceView {
        InstanceView {
            name: name.into(),
            unreachable: unreachable.into(),
            env_var: "DATABASE_URL".into(),
            declared: true,
            ..InstanceView::default()
        }
    }

    #[test]
    fn each_that_cannot_be_reached_is_named_with_who_has_its_address() {
        let held = "127.0.0.1:5432 is held by notes's db";
        let mut away = view("cache", "");
        (away.unserved, away.shared) = (true, "valkey-9".into());
        let all = [view("web", ""), view("db", held), away.clone()];
        let d = refuse(all.iter()).unwrap_err();
        assert_eq!(d.message, format!("db is not reachable: {held}"));
        assert_eq!(
            d.notes,
            ["cache is not reachable: nothing serves the shared container valkey-9 now"]
        );
        assert!(refuse([view("web", "")].iter()).is_ok());
        let d = refuse([away].iter()).unwrap_err();
        assert_eq!(d.fix.as_deref(), Some("doze up"));
    }

    /// (off, has a variable, --env) → whether a run stops for it.
    #[test]
    fn a_run_stops_for_what_it_may_use() {
        for (off, var, told, stops) in [
            (false, true, true, true),
            (false, true, false, true),
            (false, false, true, true),
            (false, false, false, true),
            (true, true, true, true),
            (true, true, false, false),
            (true, false, true, false),
            (true, false, false, false),
        ] {
            let mut v = view("db", "held");
            v.disabled = off;
            if !var {
                v.env_var.clear();
            }
            let snap = Snapshot {
                instances: vec![v],
                ..Snapshot::default()
            };
            let n = of_a_run(&snap, told).count();
            assert_eq!(n == 1, stops, "off {off}, variable {var}, --env {told}");
        }
    }
}
