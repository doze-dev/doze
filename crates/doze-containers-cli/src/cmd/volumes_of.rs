//! Whose the volumes in the engine are, by the project each names. A Linux machine's one engine serves every doze home there
//! is, so its data goes with one of them only while no volume names another home's project. Told beforehand by the engine, or
//! by its own record where none answers; and there once more by root's script, right before anything goes. A volume that names
//! no project is docker's or compose's: it goes with the data, and is named before.

use super::Run;
use super::install_plan::quote;
use crate::place::{self, Conn};
use doze_containers_client::control::{Answer, Op, VolumeView};
use doze_containers_client::labels::{STACK, is_managed};
use doze_order::Order as _;
use std::collections::BTreeMap;
use std::path::Path;

/// The engine's record of its volumes, in its data.
const RECORD: &str = "state/volumes.json";

/// The volumes there are.
pub(super) struct Volumes(Vec<Volume>);

struct Volume {
    name: String,
    anonymous: bool,
    labels: BTreeMap<String, String>,
}

impl Volumes {
    /// The projects that have volumes and are none of `own`.
    pub(super) fn others(&self, own: &[String]) -> Vec<String> {
        let mut all: Vec<String> = self
            .0
            .iter()
            .filter_map(|v| v.labels.get(STACK).cloned())
            .collect();
        all.retain(|name| !own.contains(name));
        all.order();
        all.dedup();
        all
    }

    /// The names of those that no project of `own` made, the ones that somebody named first.
    pub(super) fn foreign(self, own: &[String]) -> Vec<String> {
        let ours = |v: &Volume| {
            is_managed(&v.labels) || v.labels.get(STACK).is_some_and(|name| own.contains(name))
        };
        let mut all: Vec<Volume> = self.0.into_iter().filter(|v| !ours(v)).collect();
        all.order_by(|a, b| (a.anonymous, &a.name).cmp(&(b.anonymous, &b.name)));
        let name = |v: Volume| match v.anonymous {
            // As docker shortens an id.
            true => v.name.chars().take(12).collect(),
            false => v.name,
        };
        all.into_iter().map(name).collect()
    }
}

/// By the engine that is there (`asks`), or by its record in `data`; `None` when only root can tell. Asked, a daemon that
/// sleeps starts, and never a container.
pub(super) fn all(x: &Run<'_, '_>, asks: bool, data: &Path) -> Option<Volumes> {
    let said = asks.then(|| asked(x)).flatten();
    said.or_else(|| recorded(data)).map(Volumes)
}

fn asked(x: &Run<'_, '_>) -> Option<Vec<Volume>> {
    let mut conn = Conn::open(x, &place::of(x.io)).ok()?;
    let Ok(Answer::Volumes(all)) = conn.try_call(Op::VolumeList) else {
        return None;
    };
    let one = |v: VolumeView| Volume {
        name: v.name,
        anonymous: v.anonymous,
        labels: v.labels,
    };
    Some(all.into_iter().map(one).collect())
}

fn recorded(data: &Path) -> Option<Vec<Volume>> {
    let text = std::fs::read(data.join(RECORD)).ok()?;
    let all: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&text).ok()?;
    let one = |(name, v): (String, serde_json::Value)| {
        let labels = v
            .get("labels")
            .and_then(|l| l.as_object())
            .into_iter()
            .flatten();
        let labels = labels.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())));
        Volume {
            anonymous: v
                .get("anonymous")
                .and_then(|a| a.as_bool())
                .unwrap_or_default(),
            labels: labels.collect(),
            name,
        }
    };
    Some(all.into_iter().map(one).collect())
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
elif [ -e "$data/host/volumes" ] && [ -n "$(ls -A -- "$data/host/volumes" 2>/dev/null || echo untold)" ]; then
keeps "whose the volumes in $data are cannot be told"
fi
fi
"#,
        data = quote(data),
    )
}
