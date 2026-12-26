//! A stack may not be called what gives doze's own names: `doze lint` says so, and so does `doze up`, before it starts
//! anything.
#![allow(clippy::unwrap_used)]

use std::process::Command;

/// The stack of `folder`, whose doze.hcl begins with `stack`, is refused as one called `name`.
fn refused(tag: &str, folder: &str, stack: &str, name: &str) {
    let why = format!("a stack cannot be called \"{name}\"");
    let root = std::env::temp_dir().join(format!("dz-sn-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let project = root.join(folder);
    std::fs::create_dir_all(&project).unwrap();
    let hcl = format!("{stack}app \"api\" {{\n  run = \"true\"\n}}\n");
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
    for args in [&["lint"][..], &["up"][..], &["up", "--dry-run"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(args)
            .current_dir(&project)
            .env("DOZE_HOME", root.join("h"))
            .env("DOZE_ZONE", "on")
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
        let said = said.concat();
        assert_ne!(out.status.code(), Some(0), "{args:?}: {said}");
        assert!(said.contains(&why), "{args:?}: {said}");
        assert!(!said.contains("did not start"), "{args:?}: {said}");
    }
    assert!(
        !root
            .join("h/projects")
            .join(folder)
            .join("run/doze.pid")
            .exists()
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_stack_called_shared_is_refused_with_why() {
    refused("said", "shop", "stack = \"shared\"\n", "shared");
}

#[test]
fn and_so_is_one_that_has_the_name_of_its_folder() {
    refused("folder", "shared", "", "shared");
}

/// Its services would answer for the containers that a person runs: `web.containers.doze`.
#[test]
fn a_stack_with_names_called_containers_is_refused_too() {
    let hcl = "stack = \"Containers\"\ndefaults {\n  names = true\n}\n";
    refused("engine", "shop", hcl, "containers");
}

/// Nothing of doze's has a name under these.
#[test]
fn a_stack_may_be_called_aws_or_kafka_and_without_names_containers() {
    let names = "defaults {\n  names = true\n}\n";
    for (stack, more) in [
        ("aws", names),
        ("kafka", names),
        ("containers", "defaults {\n  names = false\n}\n"),
    ] {
        let root = std::env::temp_dir().join(format!("dz-sn-{stack}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let hcl = format!("stack = \"{stack}\"\n{more}app \"api\" {{\n  run = \"true\"\n}}\n");
        std::fs::write(root.join("doze.hcl"), hcl).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_doze"))
            .arg("lint")
            .current_dir(&root)
            .env("DOZE_HOME", root.join("h"))
            .env("DOZE_ZONE", "on")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(0), "{stack}: {said}");
    }
}
