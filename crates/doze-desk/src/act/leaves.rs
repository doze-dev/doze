//! A start that would leave data behind in another container (`shared` turned on or off, or a new name for the stack, a
//! block or the shared container), or start another major version on it, which `doze up` refuses until a person agrees: the
//! question, whose yes is the same action, with this agreed to as far as it was shown.

use super::{Button, Dialog, Fact, Span, StackAction};

/// Before `action` brings `stack` up. `leaves`: what `doze up` said of each.
#[must_use]
pub fn leaves_dialog(stack: &str, leaves: &[String], action: &StackAction) -> Dialog {
    let agreed = action.clone().leaving(leaves);
    let chosen = agreed.chosen();
    let chosen: Vec<&str> = chosen.iter().map(String::as_str).collect();
    let says = |k: &str, text: &str| Fact {
        k: k.to_owned(),
        spans: vec![Span::plain(text)],
        tone: "text".to_owned(),
    };
    let mut facts: Vec<Fact> = leaves.iter().map(|l| says("data", l)).collect();
    facts.push(says("or", "cancel: nothing is started and nothing changes"));
    Dialog {
        kind: "leaves".into(),
        needed: !leaves.is_empty(),
        title: format!("Starting {stack} is not without risk to its data · start anyway?"),
        facts,
        shown: agreed.changes().to_vec(),
        left: leaves.to_vec(),
        stack: true,
        buttons: vec![
            Button::run("Start anyway", &agreed.name(), &chosen),
            Button::cancel(),
        ],
        default: 1,
        foot: vec!["From a script: doze up --data-agreed".to_owned()],
        ..Dialog::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The yes is what was asked for, with only what was shown left behind; a change agreed to before stays agreed to.
    #[test]
    fn the_yes_is_the_same_start_without_what_was_shown() {
        let leaves = ["db moves".to_owned()];
        let up = StackAction::Up(vec!["web".into()]);
        let d = leaves_dialog("shop", &leaves, &up);
        assert_eq!(
            d.title,
            "Starting shop is not without risk to its data · start anyway?"
        );
        assert!(d.needed && d.stack && d.default == 1);
        let yes = |d: &Dialog| {
            let b = d.buttons.first()?;
            let a = StackAction::parse(&b.verb, &b.targets)?;
            Some(a.having_shown(&d.shown, &d.left))
        };
        let agreed = yes(&d);
        assert_eq!(agreed, Some(up.leaving(&leaves)));
        assert_eq!(
            agreed.map(|a| a.runs()),
            Some(vec![
                [
                    "--json",
                    "-y",
                    "up",
                    "web",
                    "--data-agreed-as",
                    r#"["db moves"]"#
                ]
                .map(String::from)
                .to_vec()
            ])
        );
        let changed = vec![doze_control::DiffersView::default()];
        let before = StackAction::ChangeShared(Box::new(StackAction::Restart), changed.clone());
        let d = leaves_dialog("shop", &leaves, &before);
        let both = StackAction::ChangeShared(
            Box::new(StackAction::LeaveData(
                Box::new(StackAction::Restart),
                leaves.to_vec(),
            )),
            changed,
        );
        assert_eq!(yes(&d), Some(both.clone()));
        let asks = both.question().unwrap_or_default().join(" ");
        assert!(
            asks.contains("lint --to-start")
                && asks.contains("--data-agreed-as [\"db moves\"]")
                && asks.contains("--change-shared-as"),
            "{asks}"
        );
        // Asked once more, it is about what is new.
        assert_eq!(
            leaves_dialog("shop", &["other".to_owned()], &both).left,
            ["other"]
        );
    }
}
