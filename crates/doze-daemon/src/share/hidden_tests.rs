//! The daemon for shared containers, looked for by a project's daemon.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::share::stand_in::{NAME, StandIn};
use doze_os::local_async::Listener;

/// Its folder is short: a socket's path has to fit in 103 bytes.
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{tag}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// What a project asks for.
fn asked() -> ShareAsk {
    ShareAsk {
        project: ShareProject {
            name: "shop".into(),
            dir: std::env::temp_dir().to_string_lossy().into_owned(),
        },
        name: NAME.into(),
        ..ShareAsk::default()
    }
}

/// It was stopped in order, and another project starts it much later: it is found then, though nothing here needs it.
#[tokio::test(start_paused = true)]
async fn the_next_one_is_found_however_late_it_comes() {
    let dir = folder("n");
    let hidden = Hidden::of(&dir, dir.join("no-such-doze"), "dev");
    let needed = hidden.needed();
    tokio::pin!(needed);
    let hours = Duration::from_secs(3 * 3600);
    assert!(tokio::time::timeout(hours, &mut needed).await.is_err());
    let socket = hidden.run.socket();
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let _next = Listener::bind(&socket).unwrap();
    let found = tokio::time::timeout(LATER + Duration::from_secs(1), needed).await;
    assert!(found.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The container of a join stops first, for as long as that takes. A start of the project waits for that, and whoever waits
/// for the start reads why: a daemon that says nothing for 10 s is given up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_that_takes_its_time_says_so() {
    let dir = folder("j");
    let hidden = Hidden::of(&dir, dir.join("no-such-doze"), "dev");
    let there = StandIn::at(&hidden.run.socket());
    let ask = asked();
    let far = "pulling postgres:18 · 3 MB of 90 MB";
    for (takes, lines, pulls) in [(0, 0, false), (7, 2, false), (4, 1, true)] {
        there.now().joins_in = Duration::from_secs(takes);
        // Its image may be what takes the time: then they read how far that is.
        there.now().pulling = pulls.then(|| doze_control::PullingView {
            said: far.into(),
            ..doze_control::PullingView::default()
        });
        let (hidden, ask) = (hidden.clone(), ask.clone());
        let said = tokio::task::spawn_blocking(move || {
            let said = std::sync::Mutex::new(Vec::new());
            let says = |line: &str| said.lock().unwrap().push(line.to_owned());
            hidden.join_saying(&ask, says).unwrap();
            said.into_inner().unwrap()
        });
        let said = said.await.unwrap();
        assert_eq!(said.len(), lines, "{said:?}");
        assert!(said.iter().all(|l| l.contains(NAME)), "{said:?}");
        assert!(said.iter().all(|l| l.contains(far) == pulls), "{said:?}");
    }
    drop(there);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A beta takes the shared containers over from a final release that is out there, and never from a newer one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_beta_is_heard_by_a_daemon_from_before_the_betas() {
    let dir = folder("b");
    let socket = Hidden::of(&dir, dir.join("no-such-doze"), "").run.socket();
    let there = StandIn::at(&socket);
    for (own, runs, takes) in [
        ("0.4.0-beta.1", "0.3.0", true),
        ("0.4.0", "0.3.0", true),
        ("0.4.0-beta.1", "0.4.0", false),
        ("0.4.0-beta.1", "0.5.0", false),
        ("dev", "0.3.0", false),
    ] {
        let mut now = there.now();
        now.told_to_end.clear();
        now.build = Some(Build {
            version: runs.into(),
            protocol: doze_module_proto::version::CURRENT.major,
            commit: String::new(),
        });
        drop(now);
        let hidden = Hidden::of(&dir, dir.join("no-such-doze"), own);
        let took = tokio::task::spawn_blocking(move || {
            let c = Client::socket(hidden.run.socket()).named("stack").dial();
            hidden.replaced(&c.unwrap())
        });
        assert_eq!(took.await.unwrap(), takes, "{own} from {runs}");
        let told = there.now().told_to_end.clone();
        let want: &[&str] = if takes { &["0.4.0"] } else { &[] };
        assert_eq!(told, want, "{own} to {runs}");
    }
    drop(there);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One that takes a connection and says nothing is named with its own way out: `doze down --now` would end the person's own
/// project, and not this one.
#[test]
fn one_that_says_nothing_is_named_with_its_own_way_out() {
    let dir = folder("q");
    let hidden = Hidden::of(&dir, dir.join("no-such-doze"), "dev");
    std::fs::create_dir_all(hidden.run.path()).unwrap();
    let _runs = crate::hold(&hidden.data).unwrap();
    let _quiet = std::os::unix::net::UnixListener::bind(hidden.run.socket()).unwrap();
    let me = std::process::id();
    let lock = hidden.run.path().join("doze.daemon.lock");
    std::fs::write(&lock, format!("{me} -\n")).unwrap();
    let who = format!("doze's daemon for shared containers (pid {me}) runs but does not answer");
    let first = hidden.there().map(drop).unwrap_err();
    // A check that comes next does not wait for the same again.
    let from = std::time::Instant::now();
    let settings = crate::share::fake::settings("postgres:17", 5432);
    let settings = serde_json::from_value(settings).unwrap();
    let checked = hidden.check(&asked(), &settings);
    let checked = checked.unwrap_err();
    assert!(from.elapsed().as_secs() < 2, "{:?}", from.elapsed());
    let connected = hidden.connect().unwrap_err();
    for why in [first, checked, connected] {
        assert!(why.starts_with(&who), "{why}");
        assert!(why.contains(&format!("kill -9 {me} ends it")), "{why}");
        assert!(!why.contains("doze down"), "{why}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
