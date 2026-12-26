//! Whose the volumes in the engine of a Linux machine are, by the project each names. One engine serves every doze home there
//! is, so its data goes with one of them only while no volume names another home's project. Told beforehand by the engine, or
//! by its own record where none answers; and once more by root's script, right before anything goes.

use super::Run;
use super::install_plan::{DATA, quote};
use crate::place::{self, Conn};
use doze_containers_client::control::{Answer, Op};
use doze_containers_client::labels::STACK;
use doze_order::Order as _;
use std::path::Path;

/// The engine's record of its volumes, in its data.
const RECORD: &str = "state/volumes.json";

/// The projects that have volumes there and are none of `own`; `None` when only root can tell. This starts the engine's daemon
/// when it sleeps, and never a container.
pub(super) fn others(x: &Run<'_, '_>, own: &[String], installed: bool) -> Option<Vec<String>> {
    let said = installed.then(|| asked(x)).flatten();
    let mut all = said.or_else(|| recorded(&x.io.host.system_file(DATA)))?;
    all.retain(|name| !own.contains(name));
    all.order();
    all.dedup();
    Some(all)
}

fn asked(x: &Run<'_, '_>) -> Option<Vec<String>> {
    let mut conn = Conn::open(x, &place::of(x.io)).ok()?;
    match conn.try_call(Op::VolumeList) {
        Ok(Answer::Volumes(all)) => Some(
            all.into_iter()
                .filter_map(|mut v| v.labels.remove(STACK))
                .collect(),
        ),
        _ => None,
    }
}

fn recorded(data: &Path) -> Option<Vec<String>> {
    let text = std::fs::read(data.join(RECORD)).ok()?;
    let all: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&text).ok()?;
    let stack = |v: &serde_json::Value| Some(v.get("labels")?.get(STACK)?.as_str()?.to_owned());
    Some(all.values().filter_map(stack).collect())
}

/// Root's look: the script ends there when a volume names a project that is none of `own`, or when that cannot be told. A
/// `data` that is a link goes as a link, with nothing in it.
pub(super) fn guard(data: &str, own: &[String]) -> String {
    let mut known = String::new();
    for name in own {
        known.push_str(" -e ");
        known.push_str(&quote(&format!("\"{STACK}\":\"{name}\"")));
    }
    format!(
        r#"data={data}
keeps () {{ printf '%s\n' "$1: nothing is removed" >&2; exit 3; }}
if [ ! -L "$data" ]; then
if [ -e "$data/{RECORD}" ]; then
all=$(tr -d ' \n\t' < "$data/{RECORD}") || all=
case $all in "{{"*"}}") ;; *) keeps "whose the volumes in $data are cannot be told" ;; esac
all=$(printf '%s\n' "$all" | grep -o '"{STACK}":"[^"]*"' | grep -vxF -e ''{known} | sort -u | cut -d'"' -f4 | tr '\n' ' ')
[ -z "$all" ] || keeps "$data has volumes of projects that are not of this doze home (${{all% }})"
elif [ -n "$(ls -A -- "$data/host/volumes" 2>/dev/null)" ]; then
keeps "whose the volumes in $data are cannot be told"
fi
fi
"#,
        data = quote(data),
    )
}
