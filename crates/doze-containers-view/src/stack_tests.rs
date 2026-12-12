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

/// A stack's off and on go to its daemon whatever the container's state; nothing of one of the person's own, or of
/// Compose's.
#[test]
fn off_and_on_go_to_the_stack_whatever_its_state() {
    use ContainerPhase::{Asleep, Created, Exited, Running};
    use StackVerb::{Off, On};
    let table: [(&str, ContainerView, StackVerb, Option<&str>); 8] = [
        (
            "a stack's, awake: off",
            post_mail(Running),
            Off,
            Some("doze off mail   (in post)"),
        ),
        (
            "a stack's, asleep: off",
            post_mail(Asleep),
            Off,
            Some("doze off mail   (in post)"),
        ),
        (
            "a stack's, stopped: on",
            post_mail(Exited),
            On,
            Some("doze on mail   (in post)"),
        ),
        (
            "a stack's, asleep: on",
            post_mail(Asleep),
            On,
            Some("doze on mail   (in post)"),
        ),
        (
            "a stack's, made: on",
            post_mail(Created),
            On,
            Some("doze on mail   (in post)"),
        ),
        ("its own: no off", container("web", Running), Off, None),
        ("its own: no on", container("web", Exited), On, None),
        (
            "Compose's: no off",
            {
                let mut c = post_mail(Running);
                c.request
                    .labels
                    .insert(crate::container::COMPOSE_PROJECT.into(), "post".into());
                c
            },
            Off,
            None,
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

/// What each front door says of a stack's off and on: done, the stack down (exit 7, nothing sent), or `dzc` alone.
#[test]
fn off_and_on_are_said_in_the_stacks_words() {
    let off = route(&post_mail(ContainerPhase::Running), StackVerb::Off).unwrap();
    assert_eq!(
        off.done(),
        "its stack post turned post-mail off, as `doze off mail` does in its folder"
    );
    let p = off.down();
    assert_eq!((p.code.id, p.code.exit), ("DZ0701", 7));
    assert_eq!(
        p.notes,
        ["turning it off is the stack's to do: nothing was asked of the engine behind its back"]
    );
    assert_eq!(p.fix.as_deref(), Some("doze up   (in post)"));
    let p = off.unreached(&Invocation::dzc());
    assert_eq!(
        p.message,
        "post-mail belongs to the stack post: turning it off is the stack's to do"
    );
    assert_eq!(p.fix.as_deref(), Some("doze off mail   (in post)"));
    let on = route(&post_mail(ContainerPhase::Exited), StackVerb::On).unwrap();
    assert_eq!(
        on.done(),
        "its stack post turned post-mail on, as `doze on mail` does in its folder"
    );
    assert_eq!(
        on.unreached(&Invocation::dzc()).fix.as_deref(),
        Some("doze on mail   (in post)")
    );
    let wake = route(&post_mail(ContainerPhase::Asleep), StackVerb::Wake).unwrap();
    assert_eq!(
        wake.done(),
        "its stack post woke post-mail, as `doze wake mail` does in its folder"
    );
}

/// A daemon that said done while the engine kept the container awake (post's: `mail` reaped in the stack, post-mail
/// running in the engine) is not believed: the sleep or off is said as not done. Asleep or stopped is done; a wake or
/// an on is never second-guessed. A daemon from before doze followed the engine is named as the cause, with the one
/// fix that works (bring the stack down and up), never a wake to undo a sleep.
#[test]
fn a_verb_the_engine_did_not_follow_is_said_as_not_done() {
    use ContainerPhase::{Asleep, Dozing, Exited, Running, Waking};
    let routed = |verb| route(&post_mail(Running), verb).unwrap();
    let table: [(StackVerb, ContainerPhase, bool); 10] = [
        (StackVerb::Sleep, Running, true),
        (StackVerb::Sleep, Dozing, true),
        (StackVerb::Sleep, Waking, true),
        (StackVerb::Sleep, Asleep, false),
        (StackVerb::Sleep, Exited, false),
        (StackVerb::Off, Running, true),
        (StackVerb::Off, Asleep, false),
        (StackVerb::Off, Exited, false),
        (StackVerb::On, Running, false),
        (StackVerb::On, Exited, false),
    ];
    for (verb, phase, refused) in table {
        for older in [false, true] {
            assert_eq!(
                routed(verb).not_done(&post_mail(phase), older).is_some(),
                refused,
                "{verb:?} then {phase:?}, older={older}"
            );
        }
    }
    let p = routed(StackVerb::Sleep)
        .not_done(&post_mail(Running), true)
        .unwrap();
    assert_eq!((p.code.id, p.code.exit), ("DZ0715", 1));
    assert_eq!(p.message, "post-mail is still awake");
    assert_eq!(p.fix.as_deref(), Some("doze down && doze up   (in post)"));
    assert_eq!(
        routed(StackVerb::Sleep)
            .not_done_said(&post_mail(Running), true)
            .unwrap(),
        "post-mail is still awake: post's daemon is from an older doze and didn't see this container wake: bring post \
         down and up"
    );
    let now = routed(StackVerb::Off)
        .not_done(&post_mail(Running), false)
        .unwrap();
    assert_eq!(
        now.fix, None,
        "a daemon of this doze checked it: nothing to type"
    );
    assert_eq!(
        routed(StackVerb::Sleep)
            .not_done_said(&post_mail(Running), false)
            .unwrap(),
        "post-mail is still awake: its stack post said it put post-mail to sleep, but the containers engine still runs \
         it"
    );
    // Never a wake suggested for a sleep that did not take.
    for older in [false, true] {
        let said = routed(StackVerb::Sleep)
            .not_done_said(&post_mail(Running), older)
            .unwrap();
        assert!(!said.contains("doze wake"), "{said}");
    }
}
