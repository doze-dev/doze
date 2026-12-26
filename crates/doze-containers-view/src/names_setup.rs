//! Turning `.doze` names on and off with `dzc` on a Mac: what is said before the one password (what changes, in plain
//! words, and how to take it back), and after every way it can go. The setup itself is doze's own (doze-names,
//! doze-doctor); a person who has Doze never sees these words.

use crate::doctor::{Check, State};
use crate::invocation::Invocation;
use crate::text::Line;

/// The row's name in `doctor`.
pub const ROW: &str = ".doze names";

/// What is missing, as the question says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The names themselves.
    Names {
        /// What there is of them.
        there: There,
        /// This Mac does not trust the certificate yet either.
        https: bool,
    },
    /// Names work; this Mac does not trust doze's certificate.
    Https,
    /// Only an old certificate is left to tidy up.
    OldCertificate,
}

/// What there is of the names' setup when some of it is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum There {
    /// Nothing.
    Nothing,
    /// Some pieces, not all.
    Partly,
    /// All of it, with a network helper from an older version.
    Older,
}

/// Who asks for the Mac's password, and when: one of sudo's here for what runs as root, and macOS's own, in its window,
/// for each change of what it trusts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Asks {
    /// Something runs as root.
    pub password: bool,
    /// macOS asks before that, about a certificate that is no longer trusted.
    pub before: bool,
    /// macOS asks after it, about the certificate to trust.
    pub after: bool,
}

impl Asks {
    /// The sentence that says so.
    fn said(self) -> &'static str {
        match (self.before, self.password, self.after) {
            (false, true, true) => {
                "Your Mac password is asked once here; then macOS asks, in its own window, whether to trust the certificate."
            }
            (true, true, false) => {
                "macOS asks first, in its own window, about the old certificate; then your Mac password is asked once here."
            }
            (true, true, true) => {
                "macOS asks in its own window about the old certificate, your Mac password is asked once here, and macOS \
                 asks again, about the new one."
            }
            (_, false, _) => {
                "macOS asks for your Mac password in its own window; nothing is asked for here."
            }
            (false, true, false) => "Your Mac password is asked once here.",
        }
    }
}

/// Before the password: what a person gets, what is put on the Mac, who asks for the password, and how it goes away
/// again; then the question.
#[must_use]
pub fn offer(missing: Missing, asks: Asks, inv: &Invocation) -> (Vec<Line>, String) {
    let (mut lines, question) = match missing {
        Missing::Names { there, https } => {
            let (first, adds, question) = match there {
                There::Nothing => (
                    "Your containers can have names: http://web.containers.doze, db.containers.doze:5432.",
                    "Turning them on adds, to this Mac:",
                    "Turn names on?",
                ),
                There::Partly => (
                    "The names of your containers are only partly set up on this Mac.",
                    "Putting them right makes sure this Mac has:",
                    "Put names right?",
                ),
                There::Older => (
                    "The names of your containers use a network helper from an older version.",
                    "Updating it puts in place again:",
                    "Update it?",
                ),
            };
            let mut lines = vec![Line::of(first), Line::of(adds)];
            lines.extend(pieces(https));
            (lines, question)
        }
        Missing::Https => (
            vec![Line::of(
                "https:// to your containers' names needs this Mac to trust a certificate made here.",
            )],
            "Trust it?",
        ),
        Missing::OldCertificate => (
            vec![
                Line::of(
                    "An earlier doze certificate is still trusted here, and no doze home that is known has its key.",
                ),
                Line::of("If you use a doze home in a temporary folder, it may be that one's."),
            ],
            "Remove it?",
        ),
    };
    lines.push(Line::of(asks.said()));
    if matches!(missing, Missing::Names { .. }) {
        lines.push(Line::new().dim(format!(
            "{} takes all of it away again.",
            inv.cmd("uninstall")
        )));
    }
    (lines, question.to_owned())
}

/// What the setup puts on the Mac.
fn pieces(https: bool) -> Vec<Line> {
    let piece = |what: &str, at: &str| Line::of(format!("  {what}")).dim(format!("  {at}"));
    let mut out = vec![
        piece(
            "a small network helper that starts with the Mac",
            "/Library/LaunchDaemons/dev.doze.*",
        ),
        piece(
            "a rule that sends .doze lookups to it, and no others",
            "/etc/resolver/doze",
        ),
    ];
    if https {
        out.push(piece(
            "a certificate made here, so https:// works too",
            "System keychain",
        ));
    }
    out
}

/// What the password is for, in sudo's own prompt.
pub const FOR_ON: &str = "turn .doze names on";
/// The same when they are taken away.
pub const FOR_OFF: &str = "take the .doze names away";

/// Names are on.
#[must_use]
pub fn on() -> String {
    "names are on: http://<container>.containers.doze, and <container>.containers.doze:PORT for the rest".to_owned()
}

/// Under it, while containers that run have their names from before.
#[must_use]
pub fn running_ones() -> String {
    "containers that run already are at localhost until their names have moved: in a moment, or once they are started \
     again if their engine is an older one"
        .to_owned()
}

/// Names are on, and the certificate is not trusted: macOS's own window about it was closed, or `why` else.
#[must_use]
pub fn on_untrusted(why: Option<&str>, inv: &Invocation) -> String {
    let again = inv.cmd("doctor");
    match why {
        None => format!(
            "names are on over http://; https:// is not trusted here, since macOS's window was closed: {again} asks again"
        ),
        Some(why) => format!(
            "names are on over http://; https:// is not trusted here yet ({why}): {again} tries again"
        ),
    }
}

/// Names work, and https:// to them cannot: why, and the command that puts it right.
#[must_use]
pub fn no_https(why: &str) -> String {
    format!("names work over http://; https:// does not: {why}")
}

/// Names were set up already, by this program or by Doze: nothing was changed.
#[must_use]
pub fn on_already() -> String {
    "names are already set up on this Mac: nothing changed there".to_owned()
}

/// The person said no, or there was no one to ask: what they have meanwhile, and what turns names on later.
#[must_use]
pub fn off(inv: &Invocation) -> String {
    format!(
        "names are off: containers are reached at localhost and their published port; {} turns names on",
        inv.cmd("doctor")
    )
}

/// The same on a Mac where names work already and only a part of them was to be put right.
#[must_use]
pub fn as_they_were(inv: &Invocation) -> String {
    format!(
        "names work, and their setup is as it was; {} puts the rest right",
        inv.cmd("doctor")
    )
}

/// The one line the first `dzc` says: it never asks for a password itself.
#[must_use]
pub fn hint(inv: &Invocation) -> Line {
    Line::of("  names like web.containers.doze are off: ")
        .cool(inv.cmd("doctor"))
        .text(" turns them on (one password)")
}

/// The setup cannot be made here: why.
#[must_use]
pub fn cannot(why: &str) -> String {
    format!("names were not set up: {why}")
}

/// `install --dry-run`: what stands above the script.
#[must_use]
pub fn would(missing: Missing) -> String {
    match missing {
        Missing::Names { .. } => {
            "then it would ask whether to turn .doze names on; yes runs this, as root, behind one password:"
        }
        Missing::Https => "then it would ask whether to trust doze's certificate for https; yes runs this:",
        Missing::OldCertificate => "then it would ask whether to remove an old doze certificate; yes runs this:",
    }
    .to_owned()
}

/// Uninstalling: the setup stays, and who still uses it.
#[must_use]
pub fn kept(who: &[String]) -> String {
    format!(
        "the .doze names stay set up: {} still use{} them",
        and(who),
        if who.len() == 1 { "s" } else { "" }
    )
}

/// Uninstalling: the setup went too.
#[must_use]
pub fn gone() -> String {
    "the .doze names are gone from this Mac too: the network helper, the resolver rule and the certificate".to_owned()
}

/// Uninstalling: nothing else uses the setup, and there was no way to ask, or the password was refused.
#[must_use]
pub fn left(why: Option<&str>, inv: &Invocation) -> String {
    let why = why.map(|w| format!(" ({w})")).unwrap_or_default();
    format!(
        "the .doze names are still set up{why}: {} in a terminal takes them away (one password)",
        inv.cmd("uninstall")
    )
}

/// Uninstalling with `--dry-run`.
#[must_use]
pub fn would_go(inv: &Invocation) -> Line {
    Line::of("would take the .doze names away too").dim(format!(
        " (one password; nothing else here uses them, and {} puts them back)",
        inv.cmd("install")
    ))
}

/// Before the password that takes them away.
#[must_use]
pub fn going() -> Line {
    Line::of(
        "Nothing else on this Mac uses the .doze names, so they go too: your Mac password is asked once.",
    )
}

/// `doctor`'s row when names are not set up: a choice, so a warning.
#[must_use]
pub fn row_off(inv: &Invocation) -> Check {
    Check::new(
        ROW,
        State::Warn,
        "not set up: containers are shown at localhost and their published port",
    )
    .fix(format!(
        "{}   and answer y (one password)",
        inv.cmd("doctor")
    ))
}

/// `doctor`'s row when everything is in place; `https`: this Mac trusts the certificate.
#[must_use]
pub fn row_on(fronted: bool) -> Check {
    if fronted {
        Check::new(ROW, State::Ok, "work here, over http and https")
    } else {
        Check::new(
            ROW,
            State::Warn,
            "work here with their port: nothing holds the front door",
        )
    }
}

/// `doctor`'s row beside a network helper that an older doze put there and still uses.
#[must_use]
pub fn row_older() -> Check {
    Check::new(
        ROW,
        State::Warn,
        "the network helper is the older doze's that is on this Mac, and is left to it: updating doze updates it",
    )
}

/// `doctor`'s row when they are switched off.
#[must_use]
pub fn row_switched_off() -> Check {
    Check::new(
        ROW,
        State::Ok,
        "switched off (DOZE_ZONE=off): localhost ports are shown",
    )
}

/// `a`, `a and b`, `a, b and c`.
fn and(who: &[String]) -> String {
    match who {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: Asks = Asks {
        password: true,
        before: false,
        after: true,
    };

    /// The sentence about the password follows what runs, whatever is missing: a part only macOS asks about is not
    /// said to ask here, and one that asks nothing more of macOS does not mention its window.
    #[test]
    fn who_asks_for_the_password_is_what_will() {
        for missing in [Missing::Https, Missing::OldCertificate] {
            for bits in 1..8u8 {
                let asks = Asks {
                    password: bits & 1 != 0,
                    before: bits & 2 != 0,
                    after: bits & 4 != 0,
                };
                let (lines, _) = offer(missing, asks, &Invocation::dzc());
                let said = lines.last().map(Line::plain).unwrap_or_default();
                assert_eq!(
                    said.contains("asked once here"),
                    asks.password,
                    "{asks:?}: {said}"
                );
                assert_eq!(
                    said.contains("window"),
                    asks.before || asks.after,
                    "{asks:?}: {said}"
                );
            }
        }
    }

    #[test]
    fn the_offer_says_what_changes_who_asks_and_how_it_goes_away() {
        for there in [There::Nothing, There::Partly, There::Older] {
            let (lines, _) = offer(
                Missing::Names { there, https: true },
                BOTH,
                &Invocation::dzc(),
            );
            let all = lines.iter().map(Line::plain).collect::<Vec<_>>().join("\n");
            for said in [
                "network helper",
                "/etc/resolver/doze",
                "certificate",
                "password is asked once",
                "dzc uninstall",
            ] {
                assert!(all.contains(said), "{said}: {all}");
            }
            let (lines, _) = offer(
                Missing::Names {
                    there,
                    https: false,
                },
                Asks {
                    after: false,
                    ..BOTH
                },
                &Invocation::dzc(),
            );
            assert!(
                lines.iter().all(|l| !l.plain().contains("certificate")),
                "{there:?}"
            );
        }
    }

    /// A home in a temporary folder is written down nowhere, so nobody can say that nothing uses the certificate.
    #[test]
    fn an_old_certificate_is_not_said_to_be_unused() {
        let (lines, question) = offer(Missing::OldCertificate, BOTH, &Invocation::dzc());
        let all = lines.iter().map(Line::plain).collect::<Vec<_>>().join("\n");
        assert!(
            all.contains("that is known") && all.contains("temporary folder"),
            "{all}"
        );
        assert!(!all.contains("nothing uses it") && question == "Remove it?");
    }

    #[test]
    fn who_keeps_them_is_listed_as_a_person_would() {
        let who = |n: usize| {
            ["Doze.app", "2 projects", "doze"]
                .iter()
                .take(n)
                .map(|s| (*s).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kept(&who(1)),
            "the .doze names stay set up: Doze.app still uses them"
        );
        assert_eq!(
            kept(&who(3)),
            "the .doze names stay set up: Doze.app, 2 projects and doze still use them"
        );
    }

    #[test]
    fn being_off_says_what_there_is_instead_and_the_command() {
        let said = off(&Invocation::dzc());
        assert!(
            said.contains("localhost") && said.contains("dzc doctor"),
            "{said}"
        );
        assert!(left(None, &Invocation::dzc()).contains("dzc uninstall in a terminal"));
        assert_eq!(row_off(&Invocation::dzc()).state, State::Warn);
    }
}
