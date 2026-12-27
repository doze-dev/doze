//! Who else uses the engine of this computer. On Linux one engine serves everybody in its group and each of their doze homes, so
//! what one person takes off is everybody's. A look that fails is never taken for "nobody": then it cannot be told, and
//! what would be deleted stays.

use super::Run;
use super::install;
use super::install_plan::{self as plan, GROUP, quote};
use doze_names::known_homes;
use std::path::{Path, PathBuf};

/// `getent`'s exit code when the group, or person, it was asked for does not exist.
const NO_SUCH: i32 = 2;

/// Everybody in the engine's group but the person who asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Users {
    /// The others, by name.
    pub others: Vec<String>,
    /// Why there may be more of them than could be told.
    pub untold: Option<String>,
    /// The person's other doze homes that have projects.
    pub homes: Vec<PathBuf>,
    /// The list of those homes keeps the engine, by what it says or because it cannot be read.
    pub by_list: bool,
    /// Whether the group's list names the person who asks. Whose own first group it is cannot leave it.
    pub listed: bool,
}

impl Users {
    /// Whether the engine is, or may be, somebody else's too.
    pub(crate) fn any(&self) -> bool {
        !self.others.is_empty() || self.untold.is_some() || !self.homes.is_empty()
    }

    /// The homes, for a person.
    pub(crate) fn homes_said(&self) -> impl Iterator<Item = String> + '_ {
        let said = |home: &PathBuf| format!("the doze home {}", doze_os::fs::shown(home));
        self.homes.iter().map(said)
    }
}

/// Looks, for the person `me`.
pub(crate) fn look(x: &Run<'_, '_>, me: Option<&str>) -> Users {
    let mut users = in_group(x, me);
    match homes(x) {
        Ok(homes) => {
            users.by_list = !homes.is_empty();
            users.homes = homes;
        }
        Err(why) => {
            users.by_list = true;
            users.untold = users.untold.or(Some(why));
        }
    }
    users
}

/// The person's other doze homes that have projects, or may: a daemon that sleeps keeps its volumes in the engine.
fn homes(x: &Run<'_, '_>) -> Result<Vec<PathBuf>, String> {
    let Some(own) = x.io.host.person_home() else {
        return Ok(Vec::new());
    };
    let mut all = known_homes::known(&own).map_err(|why| why.to_string())?;
    // Another line than a folder's whole path is none of doze's.
    all.retain(|h| h.is_absolute());
    all.insert(0, own);
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    all.retain(|h| real(h) != real(&x.io.home) && may_have_projects(h));
    Ok(all)
}

/// Whether there is a project in `home`. One on a disk that is not connected may have some.
pub(super) fn may_have_projects(home: &Path) -> bool {
    match std::fs::read_dir(home.join("projects")) {
        Ok(all) => all.flatten().any(|e| e.path().is_dir()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            !home.is_dir() && !known_homes::gone(home)
        }
        Err(_) => true,
    }
}

fn in_group(x: &Run<'_, '_>, me: Option<&str>) -> Users {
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
        homes: Vec::new(),
        by_list: false,
        listed: plan::members(&group).any(|who| Some(who) == me),
    }
}

/// Root's look, right before the engine goes: its script ends there when somebody uses the engine now who is none of `known`,
/// or when that cannot be told. The password may have been waited for.
pub(super) fn guard<'a>(known: impl IntoIterator<Item = &'a str>) -> String {
    let known: String = known.into_iter().map(|who| quote(who) + "|").collect();
    format!(
        r#"set -f
joined () {{ printf '%s\n' "$1: the engine stays" >&2; exit 3; }}
said=0
group=$(getent group {GROUP}) || said=$?
case $said in 0|{NO_SUCH}) ;; *) joined 'who uses it cannot be told' ;; esac
if [ $said = 0 ]; then
people=$(getent passwd) || joined 'who uses it cannot be told'
id=$(printf '%s\n' "$group" | cut -d: -f3)
for who in $(printf '%s\n' "$group" | cut -d: -f4 | tr ',' ' ') $(printf '%s\n' "$people" | cut -d: -f1,4 | sed -n "s/:$id\$//p"); do
case $who in {known}'') ;; *) joined "the user $who uses it now" ;; esac
done
fi
set +f
"#
    )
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
