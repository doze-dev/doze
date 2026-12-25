//! A service's and a task's command built from what their blocks say (the second half of Go's
//! `decodeService` and `decodeTask`, `bootEdges` and `parseDownload`).

use crate::command::{command_config, resolve_paths};
use crate::gohcl::Decoded;
use crate::model::{
    COMMAND_ENGINE, Command, Condition, Config, Dependency, Instance, Kind, Ref, Spec as RunSpec,
    TaskDecl,
};
use doze_hcl::Value;
use doze_hcl::value::quote::go_quote;
use std::collections::BTreeMap;

const PLATFORMS: [&str; 4] = ["mac", "mac_intel", "linux", "linux_arm"];

/// Why an `outputs` entry cannot work, if it cannot: it is checked for being there as written, so a glob or a `~`
/// would never be there and the task would run on every start.
fn bad_output(o: &str) -> Option<String> {
    if o.is_empty() {
        Some("outputs: an empty path; name a file the task makes".into())
    } else if o.contains(['*', '?', '[']) {
        Some(format!(
            "outputs: {o:?} is a pattern; outputs are paths (relative to the task's dir) the run makes, not globs"
        ))
    } else if o.starts_with('~') {
        Some(format!(
            "outputs: {o:?} starts with ~, which is not expanded; write a path relative to the task's dir"
        ))
    } else {
        None
    }
}

pub(crate) fn task(
    cfg: &mut Config,
    raw: &Decoded<'_>,
    base: &str,
    name: &str,
    (after, refs): (&[Ref], &[Ref]),
) -> std::result::Result<Instance, String> {
    let (dir, env_file) = resolve_paths(base, &raw.str("dir"), &raw.str("env_file"));
    if let Some(bad) = raw.list("outputs").iter().find_map(|o| bad_output(o)) {
        return Err(bad);
    }
    let decl = TaskDecl {
        name: name.to_owned(),
        run: raw.str("run"),
        dir,
        env: raw.map("env"),
        env_file,
        inputs: raw.list("inputs"),
        outputs: raw.list("outputs"),
        manual: raw.bool("manual"),
        after: after.to_vec(),
        refs: refs.to_vec(),
    };
    let c = Command {
        run: decl.run.clone(),
        dir: decl.dir.clone(),
        env: decl.env.clone(),
        env_file: decl.env_file.clone(),
        task: true,
        inputs: decl.inputs.clone(),
        outputs: decl.outputs.clone(),
        manual: decl.manual,
        ..Command::default()
    };
    if let Some(t) = cfg.tasks.iter_mut().find(|t| t.name == name) {
        *t = decl;
    }
    let c = command_config(c, &crate::model::Restart::default(), name, 0)?;
    Ok(command_instance(Kind::Task, name, 0, c))
}

pub(crate) fn command_instance(kind: Kind, name: &str, port: u16, c: Command) -> Instance {
    Instance {
        kind: Some(kind),
        ty: COMMAND_ENGINE.into(),
        name: name.into(),
        version: "builtin".into(),
        port,
        spec: RunSpec::Command(Box::new(c)),
        ..Instance::default()
    }
}

/// Go's `bootEdges`: the body's references, then `after`, each once, with `after`'s waits.
pub(crate) fn boot_edges(
    me: &str,
    refs: &[Ref],
    after: &[Ref],
    waits: &BTreeMap<String, Condition>,
) -> Vec<Dependency> {
    let mut deps: Vec<Dependency> = Vec::new();
    for r in refs.iter().chain(after) {
        if r.name != me && !deps.iter().any(|d| d.name == r.name) {
            deps.push(Dependency {
                name: r.name.clone(),
                condition: waits.get(&r.name).copied().unwrap_or_default(),
            });
        }
    }
    deps
}

/// The endings of what a release page offers and doze does not unpack. A name with none of them may still be one: what is
/// fetched is looked at too (doze-fetch's `download`).
const NOT_UNPACKED: [&str; 16] = [
    ".zip", ".tar", ".tar.xz", ".txz", ".tar.bz2", ".tbz", ".tbz2", ".tar.zst", ".xz", ".bz2",
    ".zst", ".7z", ".dmg", ".pkg", ".deb", ".rpm",
];

/// The ending of the file `url` names, when that says doze cannot unpack it. A query is no part of the name.
fn packed_as(url: &str) -> Option<&'static str> {
    let path = url.split(['?', '#']).next()?.to_ascii_lowercase();
    // The longest that fits: `.tar.xz` says more than `.xz`.
    let fits = NOT_UNPACKED.iter().filter(|e| path.ends_with(**e));
    fits.max_by_key(|e| e.len()).copied()
}

/// Go's `parseDownload`: a URL, or a map of platform to URL. One that doze could not unpack is refused here, at the line
/// that names it, and not when the block first starts.
pub(crate) fn parse_download(v: &Value) -> std::result::Result<BTreeMap<String, String>, String> {
    if v.is_null() {
        return Ok(BTreeMap::new());
    }
    let bad = || {
        format!(
            "download takes a URL, or a map of platform ({}) to URL",
            PLATFORMS.join(", ")
        )
    };
    let check = |u: &str| {
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            return Err(format!(
                "download = {}: want an http:// or https:// URL",
                go_quote(u)
            ));
        }
        match packed_as(u) {
            Some(ending) => Err(format!(
                "download = {}: doze does not unpack a {ending}, only .tar.gz (.tgz) archives and single executables; name one of those",
                go_quote(u)
            )),
            None => Ok(()),
        }
    };
    match v {
        Value::String(u) => {
            check(u)?;
            Ok(BTreeMap::from([(String::new(), u.clone())]))
        }
        Value::Object(m) | Value::Map(_, m) => {
            let mut out = BTreeMap::new();
            for (k, e) in m {
                let Value::String(u) = e else {
                    return Err(bad());
                };
                if !PLATFORMS.contains(&k.as_str()) {
                    return Err(format!(
                        "download: {} is not a platform (want {})",
                        go_quote(k),
                        PLATFORMS.join(", ")
                    ));
                }
                check(u)?;
                out.insert(k.clone(), u.clone());
            }
            if out.is_empty() { Err(bad()) } else { Ok(out) }
        }
        _ => Err(bad()),
    }
}
