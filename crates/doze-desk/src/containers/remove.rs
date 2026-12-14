//! Remove… on a container a doze stack owns (and ⌘K's "Remove post-mail…"): removing it does not keep it gone, since
//! its stack makes it again at the next `doze up`, so the dialog says so and offers Turn off, asked of the stack's
//! daemon as Turn off on its page is, as the main answer. Remove stays, red and second, behind the Undo bar as ever.
//! The words are `doze_containers_view::stack_remove`'s. One of the person's own has no dialog: its Remove… goes
//! straight to the Undo bar, as it did.

use doze_containers_view::stack_remove;

use super::sheets::{VERB_REMOVE, VERB_TURN_OFF};
use super::state::EngineState;
use crate::act::{Button, Dialog, Span};

/// The Remove… dialog of `name` when a doze stack owns it; `None` for one of the person's own (or Compose's), and
/// for a name the engine does not list.
#[must_use]
pub fn stack_remove(e: &EngineState, name: &str) -> Option<Dialog> {
    let c = e.containers.iter().find(|c| c.name == name)?;
    let off = e.stack_off.iter().any(|n| n == name);
    let a = stack_remove::ask(c, off)?;
    let remove = Button {
        danger: true,
        ..Button::run("Remove", VERB_REMOVE, &[name])
    };
    let mut buttons = vec![Button::cancel(), remove];
    if a.turn_off.is_some() {
        buttons.push(Button::run("Turn off", VERB_TURN_OFF, &[name]).primary(true));
    }
    // ⏎ is Turn off when it is offered; once off, Cancel (Remove is never the default).
    let default = if a.turn_off.is_some() { 2 } else { 0 };
    Some(Dialog {
        kind: "containers-remove".to_owned(),
        needed: true,
        title: a.title,
        sentence: vec![Span::plain(a.sentence)],
        buttons,
        default,
        foot: vec![a.foot],
        ..Dialog::default()
    })
}

/// The Undo bar's words while a remove waits: `Removing happy_kare. Its volumes and image stay.`; for a Compose
/// project, its name and that Compose makes them again at its next up.
#[must_use]
pub fn removing(names: &[String], project: Option<&str>) -> String {
    match project {
        Some(p) => format!(
            "Removing the project {p}: {}. Their volumes and images stay; Compose makes them again at its next up.",
            crate::overview::and_list(names)
        ),
        None => format!("Removing {}. Its volumes and image stay.", names.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::{day, stack::post_mail};

    fn with(asleep: bool, off: bool) -> EngineState {
        let mut e = day();
        e.containers.push(post_mail(asleep).unwrap());
        if off {
            e.stack_off.push("post-mail".into());
        }
        e
    }

    /// A button: its label, verb, and whether it is primary and red.
    type Said<'a> = (&'a str, &'a str, bool, bool);

    fn said(d: &Dialog) -> (Vec<Said<'_>>, &str, usize) {
        let b = d
            .buttons
            .iter()
            .map(|b| (b.label.as_str(), b.verb.as_str(), b.primary, b.danger))
            .collect();
        (b, d.sentence[0].text.as_str(), d.default)
    }

    /// The dialog's words and answers by owner and state: post-mail awake or asleep offers Turn off as ⏎, Remove red
    /// and second; turned off by post, Remove alone with Cancel as ⏎. Each answer names post-mail. The person's own
    /// (happy_kare) has none: its Remove… is as it was.
    #[test]
    fn the_remove_dialog_by_owner_and_state() {
        let again =
            "post-mail belongs to the stack post, which makes it again at the next doze up. ";
        let cancel = ("Cancel", "", false, false);
        let remove = ("Remove", VERB_REMOVE, false, true);
        let turn_off = ("Turn off", VERB_TURN_OFF, true, false);
        for asleep in [false, true] {
            let d = stack_remove(&with(asleep, false), "post-mail").unwrap();
            let (b, s, default) = said(&d);
            assert_eq!(b, [cancel, remove, turn_off], "asleep {asleep}");
            assert_eq!(default, 2, "⏎ turns it off");
            assert_eq!(
                s,
                format!(
                    "{again}Turn it off to keep it gone: nothing wakes it until it is turned on."
                )
            );
            assert_eq!(d.title, "Remove post-mail?");
            assert_eq!(d.foot, ["From a terminal: doze off mail   (in post)"]);
            assert!(d.buttons[1..].iter().all(|b| b.targets == ["post-mail"]));
            assert!(!d.danger, "Turn off is the main answer, not a red dialog");
        }
        let d = stack_remove(&with(true, true), "post-mail").unwrap();
        let (b, s, default) = said(&d);
        assert_eq!(b, [cancel, remove], "off: no Turn off");
        assert_eq!(default, 0, "never Remove on ⏎");
        assert_eq!(
            s,
            format!("{again}Its stack has turned it off, which keeps it gone already.")
        );
        assert_eq!(d.foot, ["From a terminal: doze containers rm post-mail"]);
        let e = with(false, false);
        assert_eq!(stack_remove(&e, "happy_kare"), None, "the person's own");
        assert_eq!(stack_remove(&e, "nope"), None);
    }
}
