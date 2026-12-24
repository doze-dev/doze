//! `doze-app shot --act …` for the containers stacks share (`--fixture shared`): each of their questions over the
//! page, through the call its button or key makes. Acts chain with `|` (`shot_act::run`).
//!
//! - `shared-part:NAME` resets the shown stack's own part of its container `NAME`;
//! - `shared-reset`, `shared-sleep`, `shared-forget:STACK` and `shared-menu` are the open page's in Containers;
//! - `shared-url:STACK` follows Connect's way to that stack's own URL;
//! - `shared-turned:STACK` restarts a stack whose doze.hcl has just turned `shared` on;
//! - `shared-type:TEXT` types into the question's box.

use doze_control::Verb;
use doze_desk::act::StackAction;
use doze_desk::shared::{SharedAct, find};
use gpui::{Context, Window};

use crate::shell::Root;

/// Does one of them; `None` when `act` is none. Says how long to wait before the next.
pub(crate) fn start(
    root: &mut Root,
    act: &str,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Option<u64> {
    let (word, rest) = act.split_once(':').unwrap_or((act, ""));
    let acts = root.acts.clone();
    let open = root.containers.read(cx).open.clone().unwrap_or_default();
    match word {
        "shared-part" => {
            let key = root.key()?.clone();
            acts.update(cx, |a, cx| a.verb(&key, rest, Verb::Reset, cx));
        }
        "shared-reset" | "shared-sleep" => {
            let act = if word == "shared-reset" {
                SharedAct::Reset
            } else {
                SharedAct::Sleep
            };
            let page = root.containers.clone();
            page.update(cx, |c, cx| c.shared_press(&open, act, cx));
        }
        "shared-forget" => {
            let all = root.hub().shared();
            let users = &find(&all, &open)?.users;
            let dir = users.iter().find(|u| u.stack == rest)?.dir.clone();
            let page = root.containers.clone();
            page.update(cx, |c, cx| c.shared_delete(&open, &dir, cx));
        }
        "shared-url" => {
            let all = root.hub().shared();
            let u = find(&all, &open)?.users.iter().find(|u| u.stack == rest)?;
            let ev =
                crate::containers::ContainersEvent::InStack(u.key.clone()?, u.calls_it.clone());
            root.containers.update(cx, |_, cx| cx.emit(ev));
        }
        "shared-menu" => root.containers.update(cx, |c, cx| {
            c.menu = Some((
                format!("page:{open}"),
                crate::containers::row_menu::Pop::Menu,
            ));
            cx.notify();
        }),
        "shared-turned" => {
            let stacks = root.hub().stacks();
            let key = stacks.into_iter().find(|s| s.name == rest)?.key;
            acts.update(cx, |a, cx| a.stack(&key, StackAction::Restart, cx));
        }
        "shared-type" => {
            let d = root.dialog()?;
            d.update(cx, |d, cx| d.type_in(rest, window, cx));
        }
        _ => return None,
    }
    Some(600)
}
