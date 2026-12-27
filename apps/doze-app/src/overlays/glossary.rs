//! The help sheet's glossary: the words a person meets on the screens, what each means, and its tone.

use doze_display::Look;

/// The words a person meets, what each means, and its tone (Go's help.tsx glossary). A state's word is the words' own
/// (`doze_display::Look`), so the sheet cannot drift from the rows; a task's three words, which Go's sheet left out, too.
pub(super) const WORDS: [(&str, &str, &str); 20] = [
    (
        Look::Awake.word(),
        "ok",
        "running, and something used it lately",
    ),
    (
        Look::Dozing.word(),
        "warn",
        "running, quiet for a while; sleeps when its timer runs out",
    ),
    (
        Look::Waking.word(),
        "cool",
        "starting, because something asked for it",
    ),
    (
        Look::Asleep.word(),
        "dim",
        "not running, data kept; the next connection wakes it",
    ),
    (
        Look::Crashing.word(),
        "bad",
        "exits soon after starting; doze tries again, a few times",
    ),
    (
        Look::Failed.word(),
        "bad",
        "doze stopped trying; it waits for you",
    ),
    (
        Look::Tainted.word(),
        "bad",
        "its last sync did not finish; what runs may not be what doze.hcl says",
    ),
    (
        Look::Off.word(),
        "dim",
        "turned off: nothing wakes it until you switch it on",
    ),
    (
        Look::Paused.word(),
        "dim",
        "enabled = false in doze.hcl; only the file brings it back",
    ),
    (
        Look::Restarting.word(),
        "cool",
        "doze is starting the shared containers again; nothing to do",
    ),
    (
        Look::Waiting.word(),
        "cool",
        "a shared container starts empty: connections wait until each stack stopped the apps that used the old data",
    ),
    (
        Look::Refused.word(),
        "bad",
        "this stack runs without a shared container: others use it with other settings, or it could not be had",
    ),
    (
        Look::Unknown.word(),
        "dim",
        "doze cannot tell now whether a shared container runs; wake it and doze looks again",
    ),
    ("pinned", "bright", "never sleeps, whatever holds it"),
    (
        Look::Running.word(),
        "cool",
        "a task running now; it keeps nothing awake once it ends",
    ),
    (Look::Done.word(), "ok", "a task whose last run went well"),
    (
        Look::NotRun.word(),
        "dim",
        "a task that has not run yet; it runs when you say",
    ),
    (
        doze_desk::overview::Look::STOPPED.word,
        "dim",
        "the whole stack is down and nothing runs; a shared container starts with the next app that needs it",
    ),
    (
        "the switch",
        "bright",
        "on while it is up or on its way; flip it to wake or sleep",
    ),
    (
        "calls",
        "bright",
        "a reference in doze.hcl from one app to another",
    ),
];
