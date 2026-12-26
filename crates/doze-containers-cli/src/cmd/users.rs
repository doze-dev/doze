//! Who else uses the engine of this computer. On Linux one engine serves everybody in its group, so what one person takes
//! off is everybody's. A look that fails is never taken for "nobody": then it cannot be told, and what would be deleted
//! stays.

use super::Run;
use super::install;
use super::install_plan::{self as plan, GROUP};
use std::path::Path;

/// `getent`'s exit code when the group, or person, it was asked for does not exist.
const NO_SUCH: i32 = 2;

/// Everybody in the engine's group but the person who asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Users {
    /// The others, by name.
    pub others: Vec<String>,
    /// Why there may be more of them than could be told.
    pub untold: Option<String>,
    /// Whether the group's list names the person who asks. Whose own first group it is cannot leave it.
    pub listed: bool,
}

impl Users {
    /// Whether the engine is, or may be, somebody else's too.
    pub(crate) fn any(&self) -> bool {
        !self.others.is_empty() || self.untold.is_some()
    }
}

/// Looks, for the person `me`.
pub(crate) fn look(x: &Run<'_, '_>, me: Option<&str>) -> Users {
    let group = match getent(x, &["group", GROUP]) {
        Ok(Some(line)) => line,
        // No group: the engine's socket is root's alone.
        Ok(None) => return Users::default(),
        Err(why) => {
            return Users {
                untold: Some(why),
                ..Users::default()
            };
        }
    };
    let (people, untold) = match getent(x, &["passwd"]) {
        Ok(Some(people)) => (people, None),
        Ok(None) => (String::new(), Some(failed("passwd", "it names nobody"))),
        Err(why) => (String::new(), Some(why)),
    };
    Users {
        others: plan::everybody(&group, &people)
            .into_iter()
            .filter(|who| Some(*who) != me)
            .map(str::to_owned)
            .collect(),
        untold,
        listed: plan::members(&group).any(|who| Some(who) == me),
    }
}

/// What the machine's lists say; `None` when it has no such entry.
fn getent(x: &Run<'_, '_>, args: &[&str]) -> Result<Option<String>, String> {
    let list = args.first().copied().unwrap_or_default();
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match x.io.host.output(Path::new("getent"), &args) {
        Ok((0, out)) => match String::from_utf8_lossy(&out).trim() {
            "" => Err(failed(list, "it said nothing")),
            said => Ok(Some(said.to_owned())),
        },
        Ok((NO_SUCH, _)) => Ok(None),
        Ok((code, _)) => Err(failed(list, &format!("exit {code}"))),
        Err(e) => Err(failed(list, &e.to_string())),
    }
}

fn failed(list: &str, why: &str) -> String {
    format!("`getent {list}` failed: {why}")
}

/// The same for the person who asks.
pub(crate) fn beside_me(x: &Run<'_, '_>) -> Users {
    look(x, install::person(x).as_deref())
}
