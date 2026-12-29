//! No two things get one name in the engine, however they are called.
#![allow(clippy::unwrap_used)]

use super::{name_of, volume_of};
use doze_config::paths::domain_label;
use doze_config::shared_settings;
use std::collections::{BTreeSet, HashMap};

const SHARED: &str = doze_projects::shared::NAME;

/// Every text of one to `most` of these parts: the ones that names are made of, and what stands between them.
fn texts(most: usize) -> Vec<String> {
    let parts = ["shared", "a", "b", "-", ".", "_"];
    let mut all: Vec<String> = Vec::new();
    let mut last = vec![String::new()];
    for _ in 0..most {
        last = last
            .iter()
            .flat_map(|t| parts.map(|p| format!("{t}{p}")))
            .collect();
        all.extend(last.iter().cloned());
    }
    all
}

/// What doze.hcl and the shared daemon let a volume be called.
fn volumes(most: usize) -> Vec<String> {
    let named = |v: &String| v.starts_with(|c: char| c.is_ascii_alphanumeric());
    texts(most).into_iter().filter(named).collect()
}

fn shared_names() -> Vec<String> {
    let of_images = ["postgres:18.1", "x/a.b:1.2-c.d", "r.io:5000/a_b:v1.0"]
        .iter()
        .map(|i| shared_settings::name_of(i).unwrap());
    let named = texts(4)
        .into_iter()
        .filter(|n| shared_settings::valid_name(n));
    named.chain(of_images).collect()
}

/// Two shared containers with one volume would be two databases on one folder.
#[test]
fn each_shared_container_and_each_volume_of_it_has_a_name_of_its_own() {
    let volumes = volumes(3);
    let mut seen: HashMap<String, (String, String)> = HashMap::new();
    let mut containers = BTreeSet::new();
    for name in shared_names() {
        assert!(containers.insert(name_of(SHARED, &name)), "{name}");
        for volume in &volumes {
            let of = (name.clone(), volume.clone());
            if let Some(other) = seen.insert(volume_of(SHARED, &name, volume), of) {
                panic!("{name} with {volume}, and {other:?}");
            }
        }
    }
    assert!(seen.len() > 10_000);
    assert_eq!(
        volume_of(SHARED, "pg", "analytics-data"),
        "shared.pg.analytics-data"
    );
    assert_eq!(
        volume_of(SHARED, "pg-analytics", "data"),
        "shared.pg-analytics.data"
    );
}

/// A project's container of the same name would be taken for the shared one, and removed.
#[test]
fn no_stack_has_a_name_of_a_shared_container_or_of_its_volume() {
    let stacks: BTreeSet<String> = texts(4)
        .iter()
        .map(|s| domain_label(s))
        .filter(|s| !s.is_empty() && s != SHARED)
        .collect();
    let taken: BTreeSet<String> = shared_names()
        .iter()
        .flat_map(|n| {
            let its = volumes(2);
            let mut all: Vec<String> = its.iter().map(|v| volume_of(SHARED, n, v)).collect();
            all.push(name_of(SHARED, n));
            all
        })
        .collect();
    for stack in &stacks {
        for block in texts(2) {
            let container = name_of(stack, &block);
            assert!(!taken.contains(&container), "{stack} {block}: {container}");
            for volume in volumes(2) {
                let volume = volume_of(stack, &block, &volume);
                assert!(!taken.contains(&volume), "{stack} {block}: {volume}");
            }
        }
    }
    assert_eq!(name_of("shared-pg", "search"), "shared-pg-search");
    assert_eq!(name_of(SHARED, "pg-search"), "shared.pg-search");
}

/// A named pipe is not read, and so nobody waits for its writer, and the container is not made without its variables.
#[cfg(unix)]
#[test]
fn a_container_whose_env_file_is_a_pipe_is_refused_and_the_pipe_left_alone() {
    use doze_engine::stack::Planner as _;
    let s = crate::container::reset_tests::Scratch::new("env-pipe");
    std::fs::create_dir_all(s.0.join("shop")).unwrap();
    let at = s.0.join("shop/env.pipe");
    let made = std::process::Command::new("mkfifo").arg(&at).status();
    assert!(made.unwrap().success());
    let src = "container \"db\" {\n  image = \"postgres:18\"\n  env_file = \"env.pipe\"\n}\n";
    let why = crate::container::reset_tests::planner(&s.0, src)
        .blocked()
        .unwrap();
    assert!(
        why.contains("env.pipe cannot be read: it is not a regular file"),
        "{why}"
    );
    std::fs::remove_file(&at).unwrap();
    std::fs::write(&at, "A=1\n").unwrap();
    let p = crate::container::reset_tests::planner(&s.0, src);
    assert_eq!(p.want().request.env, ["A=1"]);
    assert_eq!(p.blocked(), None);
}
