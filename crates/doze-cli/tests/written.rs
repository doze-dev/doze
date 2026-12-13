//! What doze.hcl writes of each instance, as `doze --json status` says it for the app (its run line, port, domains,
//! needs in the file's order, and the file's words where it refers to another): the loader is the one reader, and the
//! app's fixtures (`doze-desk/testdata/cli/*-status.json`, whose Grid and stopped page are held to Go's) must be what
//! this CLI prints for the same files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder removed when dropped.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FIELDS: [&str; 6] = ["run", "port", "domains", "needs", "refs", "fixed"];

fn written(services: &Value) -> Vec<(String, Vec<Value>)> {
    services
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let name = s["name"].as_str().unwrap().to_owned();
            (name, FIELDS.iter().map(|f| s[*f].clone()).collect())
        })
        .collect()
}

#[test]
fn the_apps_fixtures_are_what_the_cli_prints() {
    let desk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../doze-desk/testdata");
    for stack in ["acme", "market"] {
        let dir =
            Temp(std::env::temp_dir().join(format!("dz-written-{stack}-{}", std::process::id())));
        let (project, home) = (dir.0.join("p"), dir.0.join("h"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::copy(
            desk.join(format!("go/hcl/{stack}.hcl")),
            project.join("doze.hcl"),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(["--json", "status"])
            .current_dir(&project)
            .env("DOZE_HOME", &home)
            .env_remove("DOZE_ZONE")
            .output()
            .unwrap();
        let got: Value = serde_json::from_slice(&out.stdout).expect("status --json");
        let fixture: Value = serde_json::from_str(
            &std::fs::read_to_string(desk.join(format!("cli/{stack}-status.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(
            written(&fixture["data"]["services"]),
            written(&got["data"]["services"]),
            "{stack}: the fixture is not what the CLI prints (run `doze --json status` on go/hcl/{stack}.hcl)"
        );
    }
}
