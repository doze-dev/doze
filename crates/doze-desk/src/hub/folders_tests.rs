use super::{Folders, Reader};
use crate::OnDisk;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A disk that does not answer for the folders named `dead` until it is let go.
#[derive(Default)]
struct Dead {
    free: Mutex<bool>,
    wake: Condvar,
    reads: Mutex<Vec<PathBuf>>,
}

impl Dead {
    fn read(&self, dir: &Path) -> OnDisk {
        self.reads.lock().unwrap().push(dir.to_path_buf());
        if dir.ends_with("dead") {
            let mut free = self.free.lock().unwrap();
            while !*free {
                free = self.wake.wait(free).unwrap();
            }
        }
        let mut said = OnDisk::default();
        (said.missing, said.looked) = ("looked", true);
        said
    }

    fn answer(&self) {
        *self.free.lock().unwrap() = true;
        self.wake.notify_all();
    }

    fn times(&self, dir: &str) -> usize {
        let reads = self.reads.lock().unwrap();
        reads.iter().filter(|d| *d == Path::new(dir)).count()
    }
}

fn on(disk: &Arc<Dead>) -> (Arc<Folders>, Receiver<PathBuf>) {
    let (tx, told): (Sender<PathBuf>, _) = channel();
    let tx = Mutex::new(tx);
    let disk = Arc::clone(disk);
    let by = Reader::with(move |dir, _| disk.read(dir)).silent_after(Duration::from_millis(200));
    let f = Folders::new(by, move |dir| {
        let _ = tx.lock().unwrap().send(dir.to_path_buf());
    });
    (f, told)
}

/// Whole paths on every system: one without a drive is none on Windows, and is never read.
const DEAD: &str = if cfg!(windows) {
    "C:/p/dead"
} else {
    "/p/dead"
};
const A: &str = if cfg!(windows) { "C:/p/a" } else { "/p/a" };
const B: &str = if cfg!(windows) { "C:/p/b" } else { "/p/b" };

const SOON: Duration = Duration::from_secs(10);

#[test]
fn a_folder_that_does_not_answer_holds_up_nobody() {
    let disk = Arc::new(Dead::default());
    let (f, told) = on(&disk);
    let start = Instant::now();
    assert_eq!(f.last(DEAD).missing, "", "nothing is known yet");
    f.look([DEAD, A, B].map(PathBuf::from));
    let mut seen = [told.recv_timeout(SOON), told.recv_timeout(SOON)].map(Result::unwrap);
    assert!(f.last(DEAD).silent.is_none(), "it may only be slow");
    seen.sort();
    assert_eq!(seen, [A, B].map(PathBuf::from));
    assert_eq!(f.last(A).missing, "looked");
    assert_eq!(f.last(DEAD).missing, "");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "nobody waited for it"
    );
    // Asked again and again, it is read once: no thread more for each look.
    for _ in 0..5 {
        f.look([PathBuf::from(DEAD)]);
    }
    assert_eq!(disk.times(DEAD), 1);
    // After a while it is said not to answer, once.
    std::thread::sleep(Duration::from_millis(250));
    for _ in 0..2 {
        f.look([PathBuf::from(DEAD)]);
    }
    assert_eq!(told.try_recv().as_deref(), Ok(Path::new(DEAD)));
    assert!(told.try_recv().is_err());
    assert!(f.last(DEAD).silent.is_some());
    disk.answer();
    assert_eq!(told.recv_timeout(SOON).unwrap(), Path::new(DEAD));
    assert_eq!(f.last(DEAD).missing, "looked");
    assert!(f.last(DEAD).silent.is_none());
}

#[test]
fn a_folder_that_stops_answering_leaves_the_others_to_the_next_look() {
    let disk = Arc::new(Dead::default());
    disk.answer();
    let (f, told) = on(&disk);
    let all = || [DEAD, A].map(PathBuf::from);
    f.look(all());
    for _ in 0..2 {
        told.recv_timeout(SOON).unwrap();
    }
    *disk.free.lock().unwrap() = false;
    let end = Instant::now() + SOON;
    while disk.times(A) < 2 {
        assert!(Instant::now() < end, "it was never read again");
        f.look(all());
        std::thread::sleep(Duration::from_millis(20));
    }
    // What was last read of the one that is dead now is still said.
    assert_eq!(f.last(DEAD).missing, "looked");
    disk.answer();
}

#[test]
fn who_reads_at_once_has_the_answer_and_a_relative_folder_is_never_read() {
    let d = tempfile::tempdir().unwrap();
    let f = Folders::new(Reader::at_once(), |_| panic!("told of what it was given"));
    let dir = d.path().to_string_lossy().into_owned();
    assert_eq!(f.last(&dir).missing, "doze.hcl is gone");
    assert_eq!(f.last("p"), Arc::default());
    f.keep(&std::collections::HashSet::new());
    assert!(f.state.lock().unwrap().kept.is_empty());
}

/// With no thread to be had a folder is not being read, so it is not said that it does not answer.
#[test]
fn a_folder_that_found_no_thread_is_read_at_the_next_look() {
    let (f, told) = on(&Arc::new(Dead::default()));
    crate::apart::tests::NONE.set(true);
    f.look([PathBuf::from(A)]);
    std::thread::sleep(Duration::from_millis(300));
    crate::apart::tests::NONE.set(false);
    f.look([PathBuf::from(A)]);
    assert!(f.last(A).silent.is_none());
    assert_eq!(told.recv_timeout(SOON).unwrap(), Path::new(A));
    assert_eq!(f.last(A).missing, "looked");
}
