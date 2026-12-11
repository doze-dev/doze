#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use crate::verbs::BLOCK_LABEL;

fn post_mail(phase: ContainerPhase) -> ContainerView {
    let mut c = container("post-mail", phase);
    c.stack = Some("post".into());
    c.request.labels.insert(BLOCK_LABEL.into(), "mail".into());
    c
}

/// Which asks go to a stack's daemon, by who owns the container and how it stands: a stack's sleep always, its wake
/// only while it sleeps; nothing of a container no stack owns, or one Compose made.
#[test]
fn the_route_by_owner_and_state() {
    use ContainerPhase::{Asleep, Created, Dozing, Exited, Running, Waking};
    use StackVerb::{Sleep, Wake};
    let mut compose = post_mail(Running);
    compose
        .request
        .labels
        .insert(crate::container::COMPOSE_PROJECT.into(), "post".into());
    let mut no_block = container("search", Running);
    no_block.stack = Some("market".into());
    let table: [(&str, ContainerView, StackVerb, Option<&str>); 11] = [
        (
            "a stack's, awake",
            post_mail(Running),
            Sleep,
            Some("doze sleep mail   (in post)"),
        ),
        (
            "a stack's, dozing",
            post_mail(Dozing),
            Sleep,
            Some("doze sleep mail   (in post)"),
        ),
        (
            "a stack's, asleep",
            post_mail(Asleep),
            Wake,
            Some("doze wake mail   (in post)"),
        ),
        ("a stack's, awake: no wake", post_mail(Running), Wake, None),
        ("a stack's, waking: no wake", post_mail(Waking), Wake, None),
        (
            "a stack's, stopped: the engine starts it",
            post_mail(Exited),
            Wake,
            None,
        ),
        ("a stack's, made", post_mail(Created), Wake, None),
        ("its own", container("web", Running), Sleep, None),
        ("its own, asleep", container("web", Asleep), Wake, None),
        ("Compose's", compose, Sleep, None),
        (
            "no block label: its name",
            no_block,
            Sleep,
            Some("doze sleep search   (in market)"),
        ),
    ];
    for (what, c, verb, want) in table {
        assert_eq!(route(&c, verb).map(|r| r.cmd()).as_deref(), want, "{what}");
    }
}

#[test]
fn doze_not_running_the_stack_is_exit_7_with_the_fix_in_its_folder() {
    let r = route(&post_mail(ContainerPhase::Running), StackVerb::Sleep).unwrap();
    let p = r.down();
    assert_eq!((p.code.id, p.code.exit), ("DZ0701", 7));
    assert_eq!(
        p.message,
        "post-mail belongs to the stack post, and doze is not running it"
    );
    assert_eq!(
        p.notes,
        ["its sleep is the stack's to do: nothing was asked of the engine behind its back"]
    );
    assert_eq!(p.fix.as_deref(), Some("doze up   (in post)"));
    assert_eq!(
        r.down_said(),
        "post-mail belongs to the stack post, and doze is not running it: nothing was sent. In post's folder: doze up"
    );
    let p = r.unreached(&Invocation::dzc());
    assert_eq!(
        p.message,
        "post-mail belongs to the stack post: its sleep is the stack's to do"
    );
    assert_eq!(p.notes, ["dzc does not reach doze's stacks"]);
    assert_eq!(p.fix.as_deref(), Some("doze sleep mail   (in post)"));
}
