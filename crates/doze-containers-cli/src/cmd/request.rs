//! `run`'s flags as the engine takes them: a [`ContainerRequest`]. Ports are read by doze-runspec's own parser (as
//! Docker reads them); `-v` the way Docker's CLI reads it: a path first is a folder of this machine (relative ones
//! from where the command was typed), a name first is a volume, a path alone an unnamed volume.

use super::{env_file, limits, networks};
use crate::args::RunArgs;
use doze_containers_view::problem::{Problem, codes};
use doze_runspec::{
    ContainerRequest, Mount, Propagation, Resources, RestartPolicy, parse_port_spec,
    parse_restart_policy,
};
use std::collections::BTreeMap;

pub(super) fn wrong(what: String) -> Problem {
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

/// What follows the path of a `-v`, as Docker's CLI reads it: words with commas between, at most one of each kind.
#[derive(Default)]
struct VolumeOptions {
    read_only: bool,
    nocopy: bool,
    propagation: Option<Propagation>,
}

impl VolumeOptions {
    /// `text` read, or the sentence that says what is wrong with it. SELinux's `z` and `Z` and the Mac's old
    /// consistency words ask for nothing here, as they ask nothing of Docker on a machine without them.
    fn read(text: &str) -> Result<VolumeOptions, String> {
        let mut out = VolumeOptions::default();
        let mut said: Vec<&str> = Vec::new();
        for word in text.split(',') {
            let kind = match word {
                "ro" | "rw" => {
                    out.read_only = word == "ro";
                    "ro or rw"
                }
                "z" | "Z" => "z or Z",
                "consistent" | "cached" | "delegated" => "consistency word",
                "nocopy" => {
                    out.nocopy = true;
                    "nocopy"
                }
                "" => return Err("there is an empty option after the last colon".to_owned()),
                _ => {
                    let mode = Propagation::parse(word).map_err(|_| {
                        format!(
                            "{word:?} is not an option of a mount: ro, rw, z, Z, nocopy, cached, delegated, consistent, \
                             or a propagation such as rslave"
                        )
                    })?;
                    out.propagation = Some(mode);
                    "propagation"
                }
            };
            if said.contains(&kind) {
                return Err(format!("{text}: give one {kind}"));
            }
            said.push(kind);
        }
        Ok(out)
    }

    /// `raw` without its options, and them. They come after a path, so what follows one is options even when no word of
    /// it is known.
    fn split(raw: &str) -> Result<(Vec<&str>, VolumeOptions), String> {
        let mut parts: Vec<&str> = raw.split(':').collect();
        let text = match parts.as_slice() {
            [_, target, options] if target.starts_with('/') => *options,
            [target, options] if target.starts_with('/') && !options.starts_with('/') => *options,
            _ => return Ok((parts, VolumeOptions::default())),
        };
        parts.pop();
        Ok((parts, VolumeOptions::read(text)?))
    }

    fn volume(self, name: Option<&str>, target: &str) -> Result<Mount, String> {
        if self.propagation.is_some() {
            return Err("propagation is for a folder of this machine, not a volume".to_owned());
        }
        Ok(Mount::Volume {
            name: name.map(str::to_owned),
            target: target.to_owned(),
            read_only: self.read_only,
            nocopy: self.nocopy,
            subpath: None,
        })
    }

    fn folder(self, source: &str, target: &str) -> Result<Mount, String> {
        if self.nocopy {
            return Err("nocopy is for a volume; nothing is copied into a folder".to_owned());
        }
        Ok(Mount::Bind {
            source: source.to_owned(),
            target: target.to_owned(),
            read_only: self.read_only,
            propagation: self.propagation,
        })
    }
}

/// One `-v`: `/host:/path[:options]`, `./here:/path`, `name:/path[:options]`, or `/path`.
pub(crate) fn mount(raw: &str, cwd: Option<&str>) -> Result<Mount, Problem> {
    let say = |e: String| wrong(format!("-v {raw}: {e}"));
    let (parts, options) = VolumeOptions::split(raw).map_err(say)?;
    let bad = || {
        wrong(format!(
            "-v {raw}: give it as name:/path, /folder:/path or /path"
        ))
    };
    match parts.as_slice() {
        [target] if target.starts_with('/') => options.volume(None, target).map_err(say),
        [source, target] if target.starts_with('/') && !source.is_empty() => {
            if source.starts_with('/') {
                return options.folder(source, target).map_err(say);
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
                return options.folder(&full, target).map_err(say);
            }
            options.volume(Some(source), target).map_err(say)
        }
        _ => Err(bad()),
    }
}

/// The variables of the `--env-file`s and then of `-e`; of one that is set twice the last.
fn variables(a: &RunArgs, var: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, Problem> {
    let mut all: Vec<String> = Vec::new();
    for file in &a.env_file {
        all.extend(env_file::read(file, var)?);
    }
    all.extend(env(&a.env, var));
    let mut out: Vec<String> = Vec::new();
    for one in all {
        let name = |e: &str| e.split('=').next().unwrap_or_default().to_owned();
        match out.iter_mut().find(|e| name(e) == name(&one)) {
            Some(before) => *before = one,
            None => out.push(one),
        }
    }
    Ok(out)
}

fn restart(a: &RunArgs) -> Result<RestartPolicy, Problem> {
    let Some(text) = &a.restart else {
        return Ok(RestartPolicy::No);
    };
    let policy = parse_restart_policy(text).map_err(|e| wrong(format!("--restart {text}: {e}")))?;
    if a.rm && policy != RestartPolicy::No {
        return Err(wrong(format!(
            "--restart {text} with --rm: one that is removed when it ends cannot start again; leave one of the two out"
        )));
    }
    Ok(policy)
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
    let (network_mode, extra_networks) = networks::read(&a.network, !ports.is_empty())?;
    let resources = Resources {
        memory: a.memory.as_deref().map_or(Ok(0), limits::memory)?,
        nano_cpus: a.cpus.as_deref().map_or(Ok(0), limits::cpus)?,
        ..Resources::default()
    };
    Ok(ContainerRequest {
        command: Some(a.command().to_vec()).filter(|c| !c.is_empty()),
        entrypoint: a.entrypoint.clone().map(|e| vec![e]),
        env: variables(a, var)?,
        user: a.user.clone(),
        working_dir: a.workdir.clone(),
        tty: a.tty,
        open_stdin: a.interactive,
        labels,
        mounts,
        ports,
        network_mode,
        extra_networks,
        resources,
        restart: restart(a)?,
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

    /// Every option Docker's CLI takes after a mount's path, alone and together.
    #[test]
    fn a_mounts_options_are_words_with_commas_between() {
        let of = |raw: &str| mount(raw, None).unwrap_or_else(|p| panic!("{raw}: {}", p.message));
        for (options, ro) in [
            ("ro", true),
            ("rw", false),
            ("z", false),
            ("ro,Z", true),
            ("cached", false),
            ("delegated,ro", true),
        ] {
            for source in ["/srv", "pgdata"] {
                let read_only = match of(&format!("{source}:/data:{options}")) {
                    Mount::Bind { read_only, .. } | Mount::Volume { read_only, .. } => read_only,
                    other => panic!("{other:?}"),
                };
                assert_eq!(read_only, ro, "{source} {options}");
            }
        }
        assert!(matches!(
            of("/srv:/data:ro,rslave"),
            Mount::Bind {
                read_only: true,
                propagation: Some(Propagation::RSlave),
                ..
            }
        ));
        assert!(matches!(
            of("pgdata:/data:nocopy"),
            Mount::Volume { nocopy: true, .. }
        ));
        assert!(matches!(
            of("/data:ro"),
            Mount::Volume {
                name: None,
                read_only: true,
                ..
            }
        ));
        for (raw, why) in [
            ("/srv:/data:readonly", "\"readonly\" is not an option"),
            ("/srv:/data:", "empty option"),
            ("/srv:/data:ro,rw", "give one ro or rw"),
            ("/srv:/data:nocopy", "nocopy is for a volume"),
            ("pgdata:/data:shared", "propagation is for a folder"),
        ] {
            let said = mount(raw, None).unwrap_err().message;
            assert!(said.contains(why), "{raw}: {said}");
        }
    }

    /// What is typed after `dzc run`, as a request, or why it is not one.
    fn typed(line: &[&str]) -> Result<ContainerRequest, String> {
        use clap::{CommandFactory, FromArgMatches, Parser};
        #[derive(Parser)]
        struct Typed {
            #[command(flatten)]
            run: RunArgs,
        }
        let words = std::iter::once("run").chain(line.iter().copied());
        let m = Typed::command().try_get_matches_from(words);
        let m = m.map_err(|e| e.to_string())?;
        let a = Typed::from_arg_matches(&m).unwrap();
        let var = |n: &str| (n == "HOME").then(|| "/home/me".to_owned());
        request(&a.run, &var).map_err(|p| p.message)
    }

    #[test]
    fn the_limits_the_policy_and_the_networks_are_the_requests() {
        let r = typed(&[
            "-m",
            "512m",
            "--cpus=1.5",
            "--restart",
            "on-failure:3",
            "--network",
            "shop",
            "--net",
            "ops",
            "nginx",
            "--memory",
            "1g",
        ])
        .unwrap();
        assert_eq!(r.resources.memory, 512 << 20);
        assert_eq!(r.resources.nano_cpus, 1_500_000_000);
        assert_eq!(r.restart, RestartPolicy::OnFailure { max_retries: 3 });
        assert_eq!(
            r.network_mode,
            doze_runspec::NetworkMode::Named("shop".into())
        );
        assert_eq!(r.extra_networks, ["ops"]);
        // What follows the image is the container's own.
        assert_eq!(r.command.unwrap(), ["--memory", "1g"]);
    }

    /// A flag of Docker's that is not taken here is said, never dropped or taken for the image.
    #[test]
    fn no_flag_is_ignored() {
        for (line, why) in [
            (&["--privileged", "nginx"][..], "--privileged"),
            (&["--gpus", "all", "nginx"], "--gpus"),
            (&["--restart", "sometimes", "nginx"], "unknown policy"),
            (&["--rm", "--restart", "always", "nginx"], "with --rm"),
            (&["--memory", "lots", "nginx"], "--memory lots"),
            (&["--cpus", "some", "nginx"], "--cpus some"),
        ] {
            let said = typed(line).unwrap_err();
            assert!(said.contains(why), "{line:?}: {said}");
        }
        assert!(typed(&["--rm", "--restart", "no", "nginx"]).is_ok());
    }

    #[test]
    fn a_variable_on_the_line_wins_over_the_files() {
        let file = std::env::temp_dir().join(format!("dzc-env-{}", std::process::id()));
        std::fs::write(&file, "A=1\nB=file\nHOME\n").unwrap();
        let path = file.to_string_lossy();
        let r = typed(&["-e", "B=line", "--env-file", &path, "nginx"]);
        let _ = std::fs::remove_file(&file);
        assert_eq!(r.unwrap().env, ["A=1", "B=line", "HOME=/home/me"]);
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
