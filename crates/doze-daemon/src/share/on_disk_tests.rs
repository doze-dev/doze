//! What is said with no daemon, beside what the daemon says.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::share::fake::{SECRET, Shared, daemon, folder, settings};
use doze_control::ShareAsk;
use doze_control::fault;
use std::path::PathBuf;

/// One ask, as both take it.
struct Ask {
    project: ShareProject,
    name: &'static str,
    image: Option<&'static str>,
}

impl Ask {
    fn settings(&self, port: u16) -> Option<SharedSettings> {
        self.image
            .map(|image| serde_json::from_value(settings(image, port)).unwrap())
    }
}

fn asks(s: &Shared) -> Vec<Ask> {
    let ask = |project: &str, name, image| Ask {
        project: s.project(project),
        name,
        image,
    };
    let nameless = Ask {
        project: ShareProject::default(),
        name: "db",
        image: Some("echo:1"),
    };
    vec![
        ask("shop", "db", Some("echo:1")),
        ask("blog", "db", Some("echo:1")),
        ask("blog", "db", Some("echo:2")),
        ask("shop", "db", None),
        ask("blog", "db", None),
        ask("shop", "other", Some("echo:1")),
        ask("shop", "other", None),
        ask("shop", "Not A Name", Some("echo:1")),
        ask("shop", "db", Some("not an image")),
        nameless,
    ]
}

/// The answer without the address, and an error as its words and code.
fn plain(answer: Result<ShareAnswer, Error>) -> Result<ShareAnswer, (String, String)> {
    match answer {
        Ok(ShareAnswer::Given(share)) => Ok(ShareAnswer::Given(ShareView {
            address: String::new(),
            ..share
        })),
        Ok(differs) => Ok(differs),
        Err(Error::Daemon { message, code }) => Err((message, code)),
        Err(e) => unreachable!("{e}"),
    }
}

/// The files under `dir` with what is in them.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            all.extend(files(&path));
        } else if path.is_file() {
            all.push((path.clone(), std::fs::read(path).unwrap()));
        }
    }
    all.sort();
    all
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_says_what_the_daemon_says_and_writes_nothing() {
    let s = daemon(&folder("on-disk")).await;
    s.told(Op::ShareReady, "db", "shop").await;
    let (asks, port) = (asks(&s), s.port);
    let mut said = Vec::new();
    for ask in &asks {
        let settings = ask.settings(port);
        let ask = ShareAsk {
            project: ask.project.clone(),
            name: ask.name.into(),
            settings: settings.map_or_else(Default::default, |s| serde_json::to_value(s).unwrap()),
            check: true,
            ..ShareAsk::default()
        };
        let r = s.call(Op::ShareJoin, ask).await;
        said.push(plain(ShareAnswer::of(Op::ShareJoin, r)));
    }
    let count = |is: fn(&Result<ShareAnswer, (String, String)>) -> bool| {
        said.iter().filter(|r| is(r)).count()
    };
    assert_eq!(count(|r| matches!(r, Ok(ShareAnswer::Given(_)))), 4);
    assert_eq!(count(|r| matches!(r, Ok(ShareAnswer::Differs(..)))), 1);
    assert_eq!(count(|r| r.is_err()), 5);
    let dir = s.stopped().await;
    let before = files(&dir);
    for (ask, said) in asks.iter().zip(said) {
        let settings = ask.settings(port);
        let told = in_folder(&dir, &ask.project, ask.name, settings.as_ref()).unwrap();
        assert_eq!(plain(told), said, "{} {:?}", ask.name, ask.image);
    }
    assert_eq!(files(&dir), before);
    // Its port is another program's now.
    let _held = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let shop = &asks[0];
    let told = in_folder(&dir, &shop.project, "db", None).unwrap();
    let (why, _) = plain(told).unwrap_err();
    assert!(
        why.contains(&format!("(pid {})", std::process::id())),
        "{why}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_daemon_is_asked_when_there_is_one_and_a_broken_record_is_said() {
    let dir = folder("on-disk-lock");
    let project = ShareProject {
        name: "shop".into(),
        dir: std::env::temp_dir().to_string_lossy().into_owned(),
    };
    let wants: SharedSettings = serde_json::from_value(settings("db:1", 5000)).unwrap();
    let ask = || in_folder(&dir, &project, "db", Some(&wants));
    // Nothing ever ran here, and nothing is made.
    assert!(matches!(ask(), Some(Ok(ShareAnswer::Given(_)))));
    assert!(!dir.exists());
    let run = crate::ctl::RunDir::of(&dir);
    std::fs::create_dir_all(run.path()).unwrap();
    let held = crate::entry::daemon_lock(&run).unwrap();
    assert!(ask().is_none(), "a daemon that did not say its name yet");
    drop(held);
    let broken = format!("{{\"db\": {{\"settings\": \"{SECRET}\"");
    std::fs::write(dir.join("shares.json"), &broken).unwrap();
    let (why, code) = plain(ask().unwrap()).unwrap_err();
    assert!(
        why.starts_with("the shared container db is not available: ")
            && why.contains("cannot be read: a mistake at line 1"),
        "{why}"
    );
    assert!(!why.contains(SECRET) && code != fault::NOT_A_USER);
    let left = std::fs::read_to_string(dir.join("shares.json")).unwrap();
    assert_eq!(left, broken);
    // It let go of the lock each time.
    assert!(crate::entry::daemon_lock(&run).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
