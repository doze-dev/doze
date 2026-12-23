//! A pull that nobody waits for any more: told to stop, or lost to its own first error, it downloads no further.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use doze_oci::{Digest, Error, HttpRequest, HttpResponse, Puller, Transport};

use crate::fake::{arm, image, reference, registry, store};
use crate::parallel::Shared;

/// A body that never ends on its own: a byte every millisecond, counted, for up to a minute.
struct Slow {
    read: Arc<AtomicU32>,
    then: Option<Arc<AtomicBool>>,
}

impl std::io::Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.read.fetch_add(1, Ordering::SeqCst);
        if n > 60_000 {
            return Ok(0);
        }
        // The client leaves once the download is under way.
        if let Some(stop) = self.then.as_ref().filter(|_| n == 20) {
            stop.store(true, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(1));
        buf[0] = 0;
        Ok(1)
    }
}

/// The fake registry, with one blob that trickles for ever and (if named) one that is not there.
struct Trickling {
    inner: Shared,
    slow: String,
    absent: Option<String>,
    read: Arc<AtomicU32>,
    asked: AtomicU32,
    stop: Option<Arc<AtomicBool>>,
}

impl Transport for Trickling {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
        let mut response = self.inner.send(request)?;
        if request.url.ends_with(&self.slow) && response.status == 200 {
            self.asked.fetch_add(1, Ordering::SeqCst);
            response.body = Box::new(Slow {
                read: self.read.clone(),
                then: self.stop.clone(),
            });
        }
        if self
            .absent
            .as_ref()
            .is_some_and(|a| request.url.ends_with(a))
        {
            // After the slow one is under way, so the two are in flight together.
            while self.read.load(Ordering::SeqCst) < 20 {
                std::thread::sleep(Duration::from_millis(1));
            }
            response.status = 404;
            response.body = Box::new(std::io::Cursor::new(Vec::new()));
        }
        Ok(response)
    }
}

fn trickling(absent: bool, stop: Option<Arc<AtomicBool>>) -> Trickling {
    let image = image();
    let mut fake = registry(&image);
    fake.open = true;
    Trickling {
        inner: Shared(Mutex::new(fake)),
        slow: Digest::of(&image.layers[1]).to_string(),
        absent: absent.then(|| Digest::of(&image.layers[0]).to_string()),
        read: Arc::new(AtomicU32::new(0)),
        asked: AtomicU32::new(0),
        stop,
    }
}

/// The client left (Ctrl-C on a pull): the download in flight ends at its next read and is not tried again. It
/// used to run to its end, with the lock every other image command waits on held meanwhile.
#[test]
fn a_pull_told_to_stop_ends_its_download_and_says_it_was_stopped() {
    for parallel in [false, true] {
        let stop = Arc::new(AtomicBool::new(false));
        let registry = trickling(false, Some(stop.clone()));
        let store = store();
        let name = reference("reg.example/team/app:1.0");
        let start = Instant::now();
        let mut puller = Puller::new(&registry, &store).stop_when(&stop);
        let pulled = if parallel {
            puller.pull_parallel(&name, &arm(), 2, &mut |_| {})
        } else {
            puller.pull(&name, &arm(), &mut |_| {})
        };
        let error = pulled.unwrap_err();
        assert!(error.is_stopped(), "{error}");
        assert_eq!(error.to_string(), "the pull was stopped");
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(
            registry.asked.load(Ordering::SeqCst),
            1,
            "a stopped download was asked for again"
        );
        assert!(
            registry.read.load(Ordering::SeqCst) < 1_000,
            "it read on after the stop"
        );
    }
}

/// One layer is not at the registry. The pull is lost at that moment: the other layer's download ends at its next
/// read, and the registry's error is the one returned. It used to be returned only after every download finished.
#[test]
fn a_parallel_pull_that_has_failed_ends_its_other_downloads() {
    let registry = trickling(true, None);
    let store = store();
    let start = Instant::now();
    let pulled = Puller::new(&registry, &store).pull_parallel(
        &reference("reg.example/team/app:1.0"),
        &arm(),
        2,
        &mut |_| {},
    );
    let error = pulled.unwrap_err();
    assert!(matches!(error, Error::Registry { .. }), "{error:?}");
    assert!(!error.is_stopped());
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
    assert!(
        registry.read.load(Ordering::SeqCst) < 5_000,
        "the other layer was downloaded to its end"
    );
}
