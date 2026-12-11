#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::container::COMPOSE_PROJECT;
use crate::container::tests::container;
use crate::verbs::BLOCK_LABEL;
use doze_containers_proto::control::ContainerPhase;

fn post_mail(phase: ContainerPhase) -> ContainerView {
    let mut c = container("post-mail", phase);
    c.stack = Some("post".into());
    c.request.labels.insert(BLOCK_LABEL.into(), "mail".into());
    c
}

const AGAIN: &str = "post-mail belongs to the stack post, which makes it again at the next doze up";

/// The Remove… dialog's words and answers by owner and state: a stack's offers Turn off (asked of its daemon as `off
/// mail`) in every state but off, and says the stack makes it again; once off, it says off keeps it gone and offers
/// only Remove. One of the person's own and one Compose made have no stack's dialog: theirs is as it was.
#[test]
fn the_remove_dialog_by_owner_and_state() {
    use ContainerPhase::{Asleep, Created, Dozing, Exited, Running, Waking};
    let keep =
        format!("{AGAIN}. Turn it off to keep it gone: nothing wakes it until it is turned on.");
    let gone = format!("{AGAIN}. Its stack has turned it off, which keeps it gone already.");
    for phase in [Running, Dozing, Waking, Asleep, Exited, Created] {
        let a = ask(&post_mail(phase), false).unwrap();
        assert_eq!(a.title, "Remove post-mail?", "{phase:?}");
        assert_eq!(a.sentence, keep, "{phase:?}");
        let off = a.turn_off.unwrap();
        assert_eq!(
            (off.verb, off.block.as_str(), off.stack.as_str()),
            (StackVerb::Off, "mail", "post"),
            "{phase:?}"
        );
        assert_eq!(a.foot, "From a terminal: doze off mail   (in post)");
        // Turned off by its stack (the engine keeps it asleep): no Turn off, Remove alone.
        let a = ask(&post_mail(phase), true).unwrap();
        assert_eq!(a.sentence, gone, "{phase:?}");
        assert_eq!(a.turn_off, None, "{phase:?}");
        assert_eq!(a.foot, "From a terminal: doze containers rm post-mail");
    }
    let mut compose = post_mail(Running);
    compose
        .request
        .labels
        .insert(COMPOSE_PROJECT.into(), "post".into());
    for (who, c) in [("own", container("web", Running)), ("compose", compose)] {
        assert_eq!(ask(&c, false), None, "{who}");
        assert_eq!(ask(&c, true), None, "{who}");
        assert_eq!(palette(&c), None, "{who}");
        assert_eq!(rm_note(&c), None, "{who}");
    }
}

/// ⌘K's row opens the same dialog: its label ends in an ellipsis, and its note says the same thing.
#[test]
fn the_palette_row_says_the_same() {
    assert_eq!(
        palette(&post_mail(ContainerPhase::Running)),
        Some((
            "Remove post-mail…".to_owned(),
            "post makes it again at doze up; Turn off keeps it gone".to_owned()
        ))
    );
}

/// `rm` still removes it; the note says the stack makes it again and gives the fix that keeps it gone.
#[test]
fn rm_says_the_stack_makes_it_again_and_how_to_keep_it_gone() {
    let lines = rm_note(&post_mail(ContainerPhase::Running)).unwrap();
    let said: Vec<String> = lines.iter().map(Line::plain).collect();
    assert_eq!(said, [AGAIN, "keep it gone: doze off mail   (in post)"]);
}
