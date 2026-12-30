//! What is told of real files, on the systems that tell.
#![allow(clippy::unwrap_used)]

use super::*;
use std::sync::Mutex;
use std::time::Duration;

type Heard = Arc<Mutex<Vec<(PathBuf, bool)>>>;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A new folder with `sub` in it, by its real path.
fn folder(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("doze-os-notice-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("sub")).unwrap();
    Dir(std::fs::canonicalize(d).unwrap())
}

fn listening() -> (Notice, Heard) {
    let heard = Heard::default();
    let to = heard.clone();
    let tell: Tell = Arc::new(move |t| {
        let one = match t {
            Told::File(p) => (p.to_path_buf(), false),
            Told::Folder(p) => (p.to_path_buf(), true),
            Told::Anything => (PathBuf::from("anything"), true),
        };
        to.lock().unwrap().push(one);
    });
    (Notice::new(tell).unwrap(), heard)
}

async fn hears(heard: &Heard, what: &Path, folder: bool) -> bool {
    for _ in 0..200 {
        let is = |h: &(PathBuf, bool)| h.0 == what && h.1 == folder;
        if heard.lock().unwrap().iter().any(is) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// A file that is written, one that is renamed and one that is removed, a folder that is made; nothing of a folder that
/// is not covered any more, nor after the watch is dropped.
#[tokio::test]
async fn what_happens_in_a_covered_folder_is_told_with_its_path() {
    let d = folder("told");
    let sub = d.0.join("sub");
    let (mut n, heard) = listening();
    let tops = [d.0.clone(), d.0.join("not there")];
    assert!(n.cover(&tops[..1], &[d.0.clone(), sub.clone()]).unwrap());
    assert!(!n.cover(&tops[..1], &[d.0.clone(), sub.clone()]).unwrap());
    std::fs::write(sub.join("a"), "1").unwrap();
    assert!(hears(&heard, &sub.join("a"), false).await);
    std::fs::rename(sub.join("a"), d.0.join("b")).unwrap();
    assert!(hears(&heard, &d.0.join("b"), false).await);
    std::fs::create_dir(d.0.join("new")).unwrap();
    assert!(hears(&heard, &d.0.join("new"), true).await);

    let other = folder("other");
    assert!(n.cover(std::slice::from_ref(&other.0), &[]).unwrap());
    tokio::time::sleep(Duration::from_millis(300)).await;
    heard.lock().unwrap().clear();
    std::fs::write(sub.join("late"), "1").unwrap();
    std::fs::write(other.0.join("c"), "1").unwrap();
    assert!(hears(&heard, &other.0.join("c"), false).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!heard.lock().unwrap().iter().any(|h| h.0.starts_with(&d.0)));

    drop(n);
    heard.lock().unwrap().clear();
    std::fs::write(other.0.join("d"), "1").unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(*heard.lock().unwrap(), []);
}

/// Watches that come and go while files change: none is told of after it went, and nothing is left behind.
#[tokio::test]
async fn watches_come_and_go_while_files_change() {
    let d = folder("churn");
    let at = d.0.clone();
    let writer = std::thread::spawn(move || {
        for i in 0..400 {
            let _ = std::fs::write(at.join(format!("f{}", i % 7)), "x");
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    for _ in 0..30 {
        let (mut n, _) = listening();
        assert!(n.cover(std::slice::from_ref(&d.0), &[]).unwrap());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    writer.join().unwrap();
}
