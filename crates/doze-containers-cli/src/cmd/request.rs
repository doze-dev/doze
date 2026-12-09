//! `run`'s flags as the engine takes them: a [`ContainerRequest`]. Ports are read by doze-runspec's own parser (as
//! Docker reads them); `-v` the way Docker's CLI reads it: a path first is a folder of this machine (relative ones
//! from where the command was typed), a name first is a volume, a path alone an unnamed volume.

use crate::args::RunArgs;
use doze_containers_view::problem::{Problem, codes};
use doze_runspec::{ContainerRequest, Mount, parse_port_spec};
use std::collections::BTreeMap;

fn wrong(what: String) -> Problem {
    Problem::new(codes::USAGE, what)
}

/// `NAME=value` as given; a bare `NAME` takes this shell's value (and is left out when it has none, as Docker does).
pub(crate) fn env(given: &[String], var: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    given
        .iter()
        .filter_map(|e| {
            if e.contains('=') {
                Some(e.clone())
            } else {
                var(e).map(|v| format!("{e}={v}"))
            }
        })
        .collect()
}

/// One `-v`: `/host:/path[:ro]`, `./here:/path`, `name:/path[:ro]`, or `/path`.
pub(crate) fn mount(raw: &str, cwd: Option<&str>) -> Result<Mount, Problem> {
    let mut parts: Vec<&str> = raw.split(':').collect();
    let read_only = match parts.last() {
        Some(&"ro") if parts.len() > 1 => {
            parts.pop();
            true
        }
        Some(&"rw") if parts.len() > 1 => {
            parts.pop();
            false
        }
        _ => false,
    };
    let bad = || {
        wrong(format!(
            "-v {raw}: give it as name:/path, /folder:/path or /path"
        ))
    };
    match parts.as_slice() {
        [target] if target.starts_with('/') => Ok(Mount::Volume {
            name: None,
            target: (*target).to_owned(),
            read_only,
            nocopy: false,
            subpath: None,
        }),
        [source, target] if target.starts_with('/') && !source.is_empty() => {
            if source.starts_with('/') {
                return Ok(bind(source, target, read_only));
            }
            if source.starts_with('.') {
                let Some(cwd) = cwd else {
                    return Err(bad());
                };
                let rel = source.trim_start_matches("./");
                let full = if rel == "." {
                    cwd.to_owned()
                } else {
                    format!("{cwd}/{rel}")
                };
                return Ok(bind(&full, target, read_only));
            }
            Ok(Mount::Volume {
                name: Some((*source).to_owned()),
                target: (*target).to_owned(),
                read_only,
                nocopy: false,
                subpath: None,
            })
        }
        _ => Err(bad()),
    }
}

fn bind(source: &str, target: &str, read_only: bool) -> Mount {
    Mount::Bind {
        source: source.to_owned(),
        target: target.to_owned(),
        read_only,
        propagation: None,
    }
}

/// Everything `run` was given, as a request.
pub(crate) fn request(
    a: &RunArgs,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<ContainerRequest, Problem> {
    let mut ports = Vec::new();
    for p in &a.publish {
        ports.extend(parse_port_spec(p).map_err(|e| wrong(format!("-p {p}: {e}")))?);
    }
    let cwd = var("PWD");
    let mut mounts = Vec::new();
    for v in &a.volume {
        mounts.push(mount(v, cwd.as_deref())?);
    }
    let mut labels = BTreeMap::new();
    for l in &a.label {
        let (k, v) = l.split_once('=').unwrap_or((l.as_str(), ""));
        labels.insert(k.to_owned(), v.to_owned());
    }
    Ok(ContainerRequest {
        command: Some(a.command.clone()).filter(|c| !c.is_empty()),
        entrypoint: a.entrypoint.clone().map(|e| vec![e]),
        env: env(&a.env, var),
        user: a.user.clone(),
        working_dir: a.workdir.clone(),
        tty: a.tty,
        open_stdin: a.interactive,
        labels,
        mounts,
        ports,
        ..ContainerRequest::default()
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_mount_is_a_folder_a_volume_or_an_unnamed_volume_as_dockers_cli_reads_it() {
        let bind = |s: &str, t: &str, ro| Mount::Bind {
            source: s.into(),
            target: t.into(),
            read_only: ro,
            propagation: None,
        };
        assert_eq!(
            mount("/srv:/data:ro", None).unwrap(),
            bind("/srv", "/data", true)
        );
        assert_eq!(
            mount("./site:/usr/share/nginx/html", Some("/home/me")).unwrap(),
            bind("/home/me/site", "/usr/share/nginx/html", false)
        );
        assert!(matches!(
            mount("pgdata:/var/lib/postgresql/data", None).unwrap(),
            Mount::Volume { name: Some(n), .. } if n == "pgdata"
        ));
        assert!(matches!(
            mount("/cache", None).unwrap(),
            Mount::Volume { name: None, .. }
        ));
        assert!(mount("nope", None).is_err());
        assert!(
            mount("./x:/y", None).is_err(),
            "a relative folder needs to know where"
        );
    }

    #[test]
    fn a_bare_variable_comes_from_this_shell_or_not_at_all() {
        let var = |n: &str| (n == "HOME").then(|| "/home/me".to_owned());
        assert_eq!(
            env(&["A=1".into(), "HOME".into(), "NOPE".into()], &var),
            ["A=1", "HOME=/home/me"]
        );
    }
}
