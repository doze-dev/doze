//! A stack may not be called what doze alone may call one: `doze lint` says so, and so does `doze up`, before it starts
//! anything.
#![allow(clippy::unwrap_used)]

use std::process::Command;

const WHY: &str = "a stack cannot be called \"shared\"";

fn refused(tag: &str, folder: &str, stack: &str) {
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
            .env_remove("DOZE_ZONE")
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
        let said = said.concat();
        assert_ne!(out.status.code(), Some(0), "{args:?}: {said}");
        assert!(said.contains(WHY), "{args:?}: {said}");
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
    refused("said", "shop", "stack = \"shared\"\n");
}

#[test]
fn and_so_is_one_that_has_the_name_of_its_folder() {
    refused("folder", "shared", "");
}
