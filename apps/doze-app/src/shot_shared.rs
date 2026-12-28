//! `doze-app shot --act …` for the containers stacks share (`--fixture shared`): each of their questions over the
//! page, through the call its button or key makes. Acts chain with `|` (`shot_act::run`).
//!
//! - `shared-reset`, `shared-sleep`, `shared-delete` and `shared-menu` are the open page's in Containers;
//! - `shared-turned:STACK` restarts a stack whose doze.hcl has just turned `shared` on;
//! - `shared-up:STACK` starts one whose doze.hcl asks for a container with other settings than others use it with;
//! - `shared-old:STACK` starts one that was in another folder before, and `shared-olds:STACK` one with several such;
//! - `shared-yes` presses the question's first button;
//! - `shared-type:TEXT` types into the question's box, and `shared-cancel` puts it away.

use doze_desk::act::StackAction;
use doze_desk::shared::SharedAct;
use gpui::{Context, Window};

use crate::overlays::dialog::DialogEvent;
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
        "shared-reset" | "shared-sleep" | "shared-delete" => {
            let act = SharedAct::of(word.trim_start_matches("shared-"))?;
            let page = root.containers.clone();
            page.update(cx, |c, cx| c.shared_press(&open, act, cx));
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
        "shared-up" => {
            let stacks = root.hub().stacks();
            let key = stacks.into_iter().find(|s| s.name == rest)?.key;
            acts.update(cx, |a, cx| a.stack(&key, StackAction::UpLast, cx));
            // The stand-in doze takes two seconds, as a start takes its time.
            return Some(4_000);
        }
        "shared-old" | "shared-olds" => {
            let stacks = root.hub().stacks();
            let key = stacks.into_iter().find(|s| s.name == rest)?.key;
            let one = if word == "shared-old" {
                "seed"
            } else {
                "seeds"
            };
            let up = StackAction::Up(vec![one.to_owned()]);
            acts.update(cx, |a, cx| a.stack(&key, up, cx));
            return Some(4_000);
        }
        // Its yes: the stand-in doze takes its time again.
        "shared-yes" => {
            let d = root.dialog()?;
            d.update(cx, |d, cx| {
                let yes = d.ask.dialog.buttons.first().cloned().unwrap_or_default();
                cx.emit(DialogEvent::Chose(yes, String::new()));
            });
            return Some(4_000);
        }
        "shared-type" => {
            let d = root.dialog()?;
            d.update(cx, |d, cx| d.type_in(rest, window, cx));
        }
        "shared-cancel" => {
            let d = root.dialog()?;
            d.update(cx, |_, cx| cx.emit(DialogEvent::Cancel));
        }
        _ => return None,
    }
    Some(600)
}
