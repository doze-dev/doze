//! Removing a container a doze stack owns does not keep it gone: its stack makes it again at the next `doze up`.
//! Turning it off does, for the stack's run (`doze off <block>`: nothing wakes it until it is turned on). Every front
//! door says it in these words: the app's Remove… dialog (and ⌘K's "Remove post-mail…", which opens it), and the
//! note after `doze containers rm` and `dzc rm`, which still remove (they were asked to by name).

use crate::stack::{Routed, StackVerb, route};
use crate::text::Line;
use crate::verbs::stack_of;
use doze_containers_proto::control::ContainerView;

/// What the Remove… dialog says and offers on a doze stack's container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveAsk {
    /// `Remove post-mail?`
    pub title: String,
    /// That its stack makes it again, and what keeps it gone.
    pub sentence: String,
    /// Turn off, the way to keep it gone (asked of the stack's daemon); `None` once its stack has turned it off.
    pub turn_off: Option<Routed>,
    /// The terminal's way of the dialog's main answer: `From a terminal: doze off mail   (in post)`.
    pub foot: String,
}

/// `post-mail belongs to the stack post, which makes it again at the next doze up`.
fn made_again(name: &str, stack: &str) -> String {
    format!("{name} belongs to the stack {stack}, which makes it again at the next doze up")
}

/// The Remove… dialog's words for `c` when a doze stack owns it (`off`: its stack has turned it off, as its daemon
/// says). `None` for one of the person's own or Compose's: their dialog is as it was.
#[must_use]
pub fn ask(c: &ContainerView, off: bool) -> Option<RemoveAsk> {
    let r = route(c, StackVerb::Off)?;
    let again = made_again(&c.name, &r.stack);
    let (sentence, foot) = if off {
        (
            format!("{again}. Its stack has turned it off, which keeps it gone already."),
            format!("From a terminal: doze containers rm {}", c.name),
        )
    } else {
        (
            format!(
                "{again}. Turn it off to keep it gone: nothing wakes it until it is turned on."
            ),
            format!("From a terminal: {}", r.cmd()),
        )
    };
    Some(RemoveAsk {
        title: format!("Remove {}?", c.name),
        sentence,
        turn_off: (!off).then_some(r),
        foot,
    })
}

/// ⌘K's row for it: `Remove post-mail…` and its note. `None` for one no doze stack owns.
#[must_use]
pub fn palette(c: &ContainerView) -> Option<(String, String)> {
    let (stack, _) = stack_of(c)?;
    Some((
        format!("Remove {}…", c.name),
        format!("{stack} makes it again at doze up; Turn off keeps it gone"),
    ))
}

/// What is said after `rm` of a container a doze stack owns: its stack makes it again, and `doze off` keeps it gone.
/// `None` for one run by hand or by Compose.
#[must_use]
pub fn rm_note(c: &ContainerView) -> Option<Vec<Line>> {
    let (stack, block) = stack_of(c)?;
    Some(vec![
        Line::of(made_again(&c.name, &stack)),
        Line::of("keep it gone: ")
            .cool(format!("doze off {block}"))
            .dim(format!("   (in {stack})")),
    ])
}

#[cfg(test)]
#[path = "stack_remove_tests.rs"]
mod tests;
