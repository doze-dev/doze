//! Parallel pulls, and layers whose connection breaks on the way.

use std::path::Path;

use doze_fs::sim::SimFs;
use doze_oci::{BlobStore, Digest, Error, HttpRequest, HttpResponse, Progress, Puller, Transport};

use crate::fake::{Fake, arm, image, reference, registry, store, urls};

/// The fake registry behind a lock, so that several threads may use it.
pub(crate) struct Shared(pub(crate) std::sync::Mutex<Fake>);

impl Transport for Shared {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
        self.0.lock().unwrap().send(request)
    }
}

#[test]
fn a_parallel_pull_fetches_largest_first_and_reports_layers_in_order() {
    let image = image();
    let shared = Shared(std::sync::Mutex::new(registry(&image)));
    let fs = SimFs::new();
    for workers in [1, 3] {
        let store = BlobStore::open(
            fs.clone(),
            Path::new(if workers == 1 { "/store" } else { "/other" }),
        )
        .unwrap();
        let mut events = Vec::new();
        let pulled = Puller::new(&shared, &store)
            .pull_parallel(
                &reference("reg.example/team/app:1.0"),
                &arm(),
                workers,
                &mut |p| events.push(p),
            )
            .unwrap();
        assert_eq!(pulled.config.config.cmd.clone().unwrap(), ["/app"]);
        assert_eq!(store.list().unwrap().len(), 5);
        let fetched: Vec<Digest> = events
            .iter()
            .filter_map(|e| match e {
                Progress::Fetched(d) => Some(d.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            fetched,
            [Digest::of(&image.layers[0]), Digest::of(&image.layers[1])],
            "in the image's order"
        );
    }
    // With one worker the order of requests shows the queue: the config, then the larger layer (the second).
    let fake = shared.0.lock().unwrap();
    let blobs: Vec<String> = urls(&fake)
        .into_iter()
        .filter(|u| u.contains("/blobs/"))
        .collect();
    let first_run = &blobs[..3];
    assert!(
        first_run[0].contains(&Digest::of(&image.config).to_string()),
        "{blobs:?}"
    );
    assert!(
        first_run[1].contains(&Digest::of(&image.layers[1]).to_string()),
        "largest first: {blobs:?}"
    );
    assert_eq!(
        fake.log
            .borrow()
            .iter()
            .filter(|r| r.url.contains("auth.example"))
            .count(),
        2,
        "one token per pull"
    );
    drop(fake);
}

#[test]
fn a_second_parallel_pull_fetches_no_blob_and_says_so() {
    let image = image();
    let shared = Shared(std::sync::Mutex::new(registry(&image)));
    let store = store();
    Puller::new(&shared, &store)
        .pull_parallel(
            &reference("reg.example/team/app:1.0"),
            &arm(),
            3,
            &mut |_| {},
        )
        .unwrap();
    let mut events = Vec::new();
    Puller::new(&shared, &store)
        .pull_parallel(
            &reference("reg.example/team/app:1.0"),
            &arm(),
            3,
            &mut |p| events.push(p),
        )
        .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Progress::Cached(_)))
            .count(),
        2
    );
}

/// A registry whose first answers for one blob break off half way, as a stalled CDN connection ends.
struct Flaky {
    inner: Shared,
    blob: String,
    breaks: std::sync::Mutex<u32>,
}

struct Broken(Vec<u8>);

impl std::io::Read for Broken {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.0.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the connection stalled",
            ));
        }
        let n = buf.len().min(self.0.len());
        buf[..n].copy_from_slice(&self.0[..n]);
        self.0.drain(..n);
        Ok(n)
    }
}

impl Transport for Flaky {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
        let mut response = self.inner.send(request)?;
        let mut breaks = self.breaks.lock().unwrap();
        if request.url.ends_with(&self.blob) && response.status == 200 && *breaks > 0 {
            *breaks -= 1;
            let mut half = Vec::new();
            std::io::Read::read_to_end(&mut response.body, &mut half).unwrap();
            half.truncate(half.len() / 2);
            response.body = Box::new(Broken(half));
        }
        Ok(response)
    }
}

#[test]
fn a_layer_whose_connection_breaks_is_fetched_again_a_bounded_number_of_times() {
    let image = image();
    let blob = Digest::of(&image.layers[1]).to_string();
    for (breaks, works) in [(2, true), (3, false)] {
        let flaky = Flaky {
            inner: Shared(std::sync::Mutex::new(registry(&image))),
            blob: blob.clone(),
            breaks: std::sync::Mutex::new(breaks),
        };
        let store = store();
        let pulled = Puller::new(&flaky, &store).pull_parallel(
            &reference("reg.example/team/app:1.0"),
            &arm(),
            2,
            &mut |_| {},
        );
        assert_eq!(pulled.is_ok(), works, "{breaks} breaks: {pulled:?}");
        assert_eq!(
            store.verify(&Digest::of(&image.layers[1])).unwrap_or(false),
            works,
            "nothing half-fetched is kept"
        );
    }
}
