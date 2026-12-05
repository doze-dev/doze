//! Checks the crate against what a real Docker engine did, case by case, from the recordings in `tests/oracle/golden`.
//!
//! `tests/oracle/run.sh` makes the recordings (it needs a Docker engine; this test does not). For every case this
//! builds the same request and image config, runs the crate, and compares field by field with what the container
//! really got. Each difference is printed as a path and two values. `LEFT` lists the differences that are left on
//! purpose, each with its reason; anything else fails the test.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

#[path = "oracle/args.rs"]
mod args;
#[path = "oracle/fs.rs"]
mod fs;
#[path = "oracle/live.rs"]
mod live;
#[path = "oracle/watch.rs"]
mod watch;

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::Path;

use doze_oci::ImageConfig;
use doze_runspec::{
    CapabilitySets, CgroupPlan, ContainerRequest, Error, ExecUser, FileKind, Host, MountPlan,
    ProcessSpec, capabilities, capability_sets, cgroup_plan, look_path, mount_plan, resolve,
    resolve_user, with_home,
};
use serde_json::Value;

/// Differences from Docker that are left as they are: case-name prefix, path prefix, and why (NOTES.md says more).
const LEFT: &[(&str, &str, &str)] = &[
    (
        "health-image-shell",
        "health.",
        "the image's health check has a StartInterval, which doze_oci::HealthCheck does not carry yet",
    ),
    (
        "user-web-bad-id",
        "error.message",
        "a passwd uid that is not a number: Docker runs the container as uid 0, the crate finds no such user",
    ),
    (
        "err-cpus-tiny",
        "error.message",
        "--cpus under 0.01: Docker starts runc, which fails writing cpu.max; the crate refuses at create",
    ),
    (
        "err-sysctl-",
        "error.message",
        "the docker CLI's own sysctl list refuses these before the engine is asked; the crate words it as the \
         engine does (the api-err-sysctl-* cases)",
    ),
    (
        "sysctl-",
        "error.",
        "kernel.domainname and the slash spelling: refused by the docker CLI's own list, taken by the engine (the \
         api-sysctl-* cases) and by the crate",
    ),
];

/// What was compared for one case and what differed.
#[derive(Debug)]
pub(crate) struct Report {
    case: String,
    compared: usize,
    diffs: Vec<(String, String)>,
}

impl Report {
    /// Counts one compared field and records it if the two sides differ.
    pub(crate) fn same<T: PartialEq + Debug + ?Sized>(&mut self, path: &str, docker: &T, ours: &T) {
        self.compared += 1;
        if docker != ours {
            let text = format!(
                "{}: {path}\n    docker: {docker:?}\n    ours:   {ours:?}",
                self.case
            );
            self.diffs.push((path.to_owned(), text));
        }
    }
}

/// Everything the crate works out for one case.
#[derive(Debug)]
pub(crate) struct Ours {
    pub(crate) request: ContainerRequest,
    pub(crate) spec: ProcessSpec,
    pub(crate) user: ExecUser,
    pub(crate) env: Vec<String>,
    pub(crate) caps: CapabilitySets,
    pub(crate) cgroup: CgroupPlan,
    pub(crate) plan: MountPlan,
}

/// The recordings that are not cases: the engine and the images.
#[derive(Debug)]
pub(crate) struct Context {
    pub(crate) engine: Value,
    pub(crate) images: Value,
}

pub(crate) fn strings(value: &Value) -> Vec<String> {
    let list = value.as_array().cloned().unwrap_or_default();
    list.iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

pub(crate) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn load(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn pipeline(case: &Value, context: &Context) -> Result<Ours, Error> {
    let image = &context.images[text(&case["image"])];
    let config = serde_json::json!({
        "architecture": image["architecture"], "os": image["os"], "config": image["config"],
    });
    let image_config = ImageConfig::parse(config.to_string().as_bytes()).unwrap();
    let request = args::request(&strings(&case["args"]), &strings(&case["cmd"]))?;
    let client_env: BTreeMap<String, String> =
        serde_json::from_value(case["client_env"].clone()).unwrap();
    let host = Host {
        container_id: text(&case["inspect"]["Id"]).to_owned(),
        client_env,
        hostname: text(&context.engine["host_hostname"]).to_owned(),
    };
    let spec = resolve(&image_config, &request, &host)?;
    let caps = capabilities(request.privileged, &request.cap_add, &request.cap_drop)?;
    let ncpu = u32::try_from(context.engine["ncpu"].as_u64().unwrap()).unwrap();
    let cgroup = cgroup_plan(&request.resources, ncpu)?;
    let plan = mount_plan(&request, &spec.image_volumes)?;
    let (passwd, group) = (text(&image["passwd"]), text(&image["group"]));
    let user = resolve_user(
        &spec.user,
        passwd.as_bytes(),
        group.as_bytes(),
        &request.group_add,
    )?;
    let env = with_home(spec.env.clone(), &user.home);
    Ok(Ours {
        caps: capability_sets(&caps, user.uid),
        request,
        spec,
        user,
        env,
        cgroup,
        plan,
    })
}

fn clean(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

/// Looks the command up as the engine would, over the files the recording found in the image.
fn find_command(case: &Value, ours: &Ours) -> Result<String, Error> {
    let workdir = &ours.spec.working_dir;
    let mut files = BTreeMap::new();
    if let Some(found) = case["path_probe"].as_object() {
        for (path, kind) in found {
            let absolute = if path.starts_with('/') {
                clean(path)
            } else {
                clean(&format!("{workdir}/{path}"))
            };
            let kind = match text(kind) {
                "executable" => FileKind::Executable,
                "directory" => FileKind::Directory,
                "not-executable" => FileKind::NotExecutable,
                _ => FileKind::Missing,
            };
            files.insert(absolute, kind);
        }
    }
    let argv0 = ours.spec.argv.first().unwrap();
    let path = doze_runspec::env_value(&ours.env, "PATH");
    look_path(argv0, path, workdir, |p| {
        files.get(p).copied().unwrap_or(FileKind::Missing)
    })
}

/// A case the docker CLI was expected to refuse: the message and the exit code, or that it ran after all.
fn compare_failure(case: &Value, context: &Context, report: &mut Report) {
    let docker_code = case["run"]["exit_code"].as_i64().unwrap();
    let stderr = text(&case["run"]["stderr"]);
    let ours = pipeline(case, context).and_then(|ours| {
        if case["path_probe"].is_object() {
            find_command(case, &ours)?;
        }
        Ok(())
    });
    let (our_code, message) = match &ours {
        Ok(()) => (0, String::new()),
        Err(Error::Exec { message, exit_code }) => (i64::from(*exit_code), message.clone()),
        Err(other) => (125, other.to_string()),
    };
    report.same("error.exit_code", &docker_code, &our_code);
    let found = if stderr.contains(&message) {
        message.clone()
    } else {
        stderr.lines().next().unwrap_or("").to_owned()
    };
    report.same("error.message", &found, &message);
}

fn compare_case(case: &Value, context: &Context) -> Report {
    let mut report = Report {
        case: text(&case["name"]).to_owned(),
        compared: 0,
        diffs: Vec::new(),
    };
    let ran = case["run"]["exit_code"] == 0;
    match text(&case["kind"]) {
        "fail" => compare_failure(case, context, &mut report),
        _ if !ran => compare_failure(case, context, &mut report),
        kind => match pipeline(case, context) {
            Err(error) => report.same("error.message", "", error.to_string().as_str()),
            Ok(_)
                if kind == "live"
                    && case["probe"]["kernel_names"]
                        .as_array()
                        .is_none_or(Vec::is_empty) =>
            {
                report.same("probe", "the recording has no probe", "");
            }
            Ok(ours) if kind == "live" => {
                live::compare(case, context, &ours, &mut report);
                fs::compare(case, &ours, &mut report);
            }
            Ok(ours) if kind == "restart" => watch::restarts(case, &ours, &mut report),
            Ok(ours) => watch::health(case, &ours, &mut report),
        },
    }
    report
}

#[test]
fn docker_did_what_the_crate_says() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/golden");
    let context = Context {
        engine: load(&golden.join("_engine.json")),
        images: load(&golden.join("_images.json")),
    };
    let mut names: Vec<_> = std::fs::read_dir(&golden)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    let (mut cases, mut compared, mut failed, mut left) = (0, 0, Vec::new(), Vec::new());
    let mut used = vec![false; LEFT.len()];
    for path in names
        .iter()
        .filter(|p| !p.file_name().unwrap().to_str().unwrap().starts_with('_'))
    {
        let report = compare_case(&load(path), &context);
        cases += 1;
        compared += report.compared;
        for (field, text) in report.diffs {
            let known = LEFT
                .iter()
                .position(|(case, at, _)| report.case.starts_with(case) && field.starts_with(at));
            match known {
                Some(at) => {
                    used[at] = true;
                    left.push(text);
                }
                None => failed.push(text),
            }
        }
    }
    println!(
        "{cases} cases, {compared} fields compared, {} differences left on purpose, {} not",
        left.len(),
        failed.len()
    );
    for (entry, used) in LEFT.iter().zip(&used) {
        assert!(
            used,
            "LEFT entry {entry:?} matches nothing any more: remove it"
        );
    }
    assert!(cases >= 60, "only {cases} recordings found");
    assert!(failed.is_empty(), "\n{}\n", failed.join("\n"));
}
