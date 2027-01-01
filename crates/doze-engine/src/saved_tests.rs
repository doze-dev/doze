//! The first look at the files comes late, as on a machine that is too busy for it: no save of an `env_file` is lost. And a save
//! that is undone while the app is replaced for it.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::{Probe, ProcessSpec, Service, Step};
use std::time::Instant;

struct Project {
    dir: tempfile::TempDir,
    e: Engine,
}

impl Project {
    /// `api` runs `script`, where `$0` is its `env_file` and `tried` has the KEY of each start. No file is looked at yet.
    fn new(script: &str, on_ready: Vec<Step>) -> Project {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.env");
        std::fs::write(&file, "KEY=one\n").unwrap();
        let script = format!("echo $KEY >> \"$0.tried\"; {script}");
        let run = ["sh", "-c", &script, &file.to_string_lossy()].map(str::to_owned);
        let mut spec = ProcessSpec::new(run.to_vec(), dir.path());
        spec.env_file = Some(file);
        spec.ready = Some(Probe::Log("listening".into()));
        spec.on_ready = on_ready;
        let e = Engine::builder("t", dir.path())
            .service(Service::process("api", spec))
            .build()
            .unwrap();
        e.watch_hub().hold();
        Project { dir, e }
    }

    fn save(&self, text: &str) {
        std::fs::write(self.dir.path().join("app.env"), text).unwrap();
    }

    fn tried(&self) -> Vec<String> {
        let tried = std::fs::read_to_string(self.dir.path().join("app.env.tried"));
        tried
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    async fn until(&self, what: impl Fn(&Project) -> bool) {
        let begun = Instant::now();
        while !what(self) {
            let why = self.e.get("api").unwrap().last_error;
            assert!(
                begun.elapsed().as_secs() < 30,
                "{}: {why}",
                self.tried().len()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

const RUNS: &str = "echo listening; exec sleep 60";

/// It wrote its file and ended before anybody looked: it is followed all the same, and then said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_it_wrote_before_it_failed_counts() {
    let p = Project::new("echo KEY=new$$ > \"$0\"; exit 1", Vec::new());
    p.e.wake("api", Cause::Command).await.unwrap_err();
    let said = "its env_file changed during its last starts";
    let why = |p: &Project| p.e.get("api").unwrap().last_error;
    p.until(|p| why(p).contains(said)).await;
    assert_eq!(p.tried().len(), 4);
    p.e.shutdown().await;
}

/// The same, where it was ready and a step after that failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_it_wrote_before_a_step_failed_counts() {
    let script = format!("test $KEY = two || echo KEY=two > \"$0\"; {RUNS}");
    let p = Project::new(&script, vec![Step::argv(["false"])]);
    p.e.wake("api", Cause::Command).await.unwrap_err();
    p.until(|p| p.tried() == ["one", "two"]).await;
    p.e.shutdown().await;
}

/// A person mends the file as soon as the start has failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_right_after_a_failed_start_counts() {
    let p = Project::new(&format!("test $KEY = right || exit 1; {RUNS}"), Vec::new());
    p.e.wake("api", Cause::Command).await.unwrap_err();
    // What the end of the start itself has to look at is over.
    tokio::time::sleep(Duration::from_millis(500)).await;
    p.save("KEY=right\n");
    p.e.watch_hub().go_on();
    p.until(|p| p.e.get("api").unwrap().state.running()).await;
    assert_eq!(p.tried(), ["one", "right"]);
    p.e.shutdown().await;
}

/// A person saves the file as soon as the program runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_right_after_a_start_counts() {
    let p = Project::new(RUNS, Vec::new());
    p.e.wake("api", Cause::Command).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    p.save("KEY=two\n");
    p.e.watch_hub().go_on();
    p.until(|p| p.tried() == ["one", "two"]).await;
    p.e.shutdown().await;
}

/// The code is saved, and while the app stops for that it is saved otherwise, which the new program reads. When it is put back
/// during the start, that is no save of what the program has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_that_is_undone_during_the_start_is_followed() {
    let dir = tempfile::tempdir().unwrap();
    let at = |f: &str| dir.path().join(f);
    std::fs::write(at("a.ts"), "none").unwrap();
    let script = "trap 'touch stops; sleep 0.8; exit' TERM; cat a.ts > has; sleep 0.8; echo listening; while :; do sleep 0.05; done";
    let mut spec = ProcessSpec::new(["sh", "-c", script].map(str::to_owned).to_vec(), dir.path());
    spec.ready = Some(Probe::Log("listening".into()));
    let e = Engine::builder("t", dir.path())
        .service(Service::process("api", spec).watch(dir.path(), &["a.ts"]))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    let has = || std::fs::read_to_string(at("has")).unwrap_or_default();
    let until = async |what: &dyn Fn() -> bool| {
        let begun = Instant::now();
        while !what() {
            assert!(begun.elapsed().as_secs() < 30, "{}", has());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(at("a.ts"), "good").unwrap();
    until(&|| at("stops").exists()).await;
    std::fs::write(at("a.ts"), "bad").unwrap();
    until(&|| has() == "bad").await;
    std::fs::write(at("a.ts"), "good").unwrap();
    until(&|| has() == "good").await;
    e.shutdown().await;
}
