//! A layer's bytes from the registry into the store, tried again when the connection fails, and handed to a
//! [`LayerTap`] as they arrive.

use std::sync::{Mutex, PoisonError};

use doze_fs::fs::Fs;

use crate::error::Error;
use crate::manifest::{Descriptor, ImageManifest};
use crate::reference::Reference;

use super::http::Transport;
use super::{Authorization, Progress, Puller};

/// How many times a layer is asked for before its pull fails.
const BLOB_ATTEMPTS: u64 = 3;

/// Where a layer's bytes can go as well as into the store, as they arrive: what lets a caller convert a layer while
/// it downloads. Asked once per attempt at a layer, from the thread fetching it.
pub trait LayerTap: Sync {
    /// The image's manifest for the platform, once it is known and before any layer is fetched.
    fn resolved(&self, _manifest: &ImageManifest) {}

    /// A sink for `layer`'s bytes, or none (the layer is only stored).
    fn open(&self, layer: &Descriptor) -> Option<Box<dyn TapSink>>;
}

/// One attempt at a layer's bytes, in order. Dropped without [`TapSink::complete`], the attempt failed (the
/// connection, the digest, the size): what the sink made of the bytes must not be used.
pub trait TapSink: Send {
    /// The next bytes of the blob.
    fn write(&mut self, bytes: &[u8]);
    /// Every byte was written, and the blob matched its digest and its size and is in the store.
    fn complete(self: Box<Self>);
}

/// A reader that hands what it reads to a tap as well, and reads no more once its pull is halted.
struct Tee<'s, R> {
    inner: R,
    sink: Option<&'s mut dyn TapSink>,
    halted: &'s dyn Fn() -> bool,
}

impl<R: std::io::Read> std::io::Read for Tee<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.halted)() {
            return Err(std::io::Error::other(crate::error::Stopped));
        }
        let n = self.inner.read(buf)?;
        if let (Some(sink), Some(read)) = (self.sink.as_mut(), buf.get(..n)) {
            sink.write(read);
        }
        Ok(n)
    }
}

impl<T: Transport, F: Fs> Puller<'_, T, F> {
    pub(super) fn layer(
        &mut self,
        reference: &Reference,
        layer: &Descriptor,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), Error> {
        if self.store.size(&layer.digest)? == Some(layer.size) {
            progress(Progress::Cached(layer.digest.clone()));
            return Ok(());
        }
        progress(Progress::Fetching(layer.digest.clone(), layer.size));
        let known = Mutex::new(self.authorization.take());
        let fetched = self.fetch_layer(reference, layer, &known);
        self.authorization = known.into_inner().unwrap_or_else(PoisonError::into_inner);
        fetched?;
        progress(Progress::Fetched(layer.digest.clone()));
        Ok(())
    }

    /// One layer into the store, checked against its digest and its size; a connection that fails or stalls on
    /// the way is tried again, [`BLOB_ATTEMPTS`] times in all, a second and then two apart (a CDN connection that
    /// stops sending is the common case; the transport ends it).
    pub(super) fn fetch_layer(
        &self,
        reference: &Reference,
        layer: &Descriptor,
        known: &Authorization,
    ) -> Result<(), Error> {
        let mut attempt = 1;
        loop {
            match self.fetch_layer_once(reference, layer, known) {
                Err(e) if attempt < BLOB_ATTEMPTS && on_the_wire(&e) && !self.halted() => {
                    std::thread::sleep(std::time::Duration::from_secs(attempt));
                    attempt += 1;
                }
                done => return done,
            }
        }
    }

    fn fetch_layer_once(
        &self,
        reference: &Reference,
        layer: &Descriptor,
        known: &Authorization,
    ) -> Result<(), Error> {
        let response =
            self.get_shared(reference, &format!("/blobs/{}", layer.digest), None, known)?;
        let mut sink = self.tap.and_then(|tap| tap.open(layer));
        let body = Tee {
            inner: response.body,
            sink: sink.as_deref_mut().map(|s| s as &mut dyn TapSink),
            halted: &|| self.halted(),
        };
        let (_, len) = self
            .store
            .put_from(body, Some(&layer.digest), Some(layer.size))?;
        if len != layer.size {
            // The right bytes for the digest but not the size the manifest gave: the manifest is wrong. The blob
            // stays: it is what its digest says, and it may have been here before this pull, as part of another
            // image. Nothing names it for this one, so the store's collector takes it if nothing else does.
            return Err(Error::Unsupported(format!(
                "layer {} is {len} bytes; its manifest says {}",
                layer.digest, layer.size
            )));
        }
        if let Some(sink) = sink {
            sink.complete();
        }
        Ok(())
    }
}

/// Whether an error is the connection's (worth asking again), not the disk's or the registry's.
fn on_the_wire(error: &Error) -> bool {
    use std::io::ErrorKind::{
        BrokenPipe, ConnectionAborted, ConnectionReset, TimedOut, UnexpectedEof,
    };
    match error {
        Error::Transport(_) => true,
        Error::Io(e) => matches!(
            e.kind(),
            TimedOut | ConnectionReset | ConnectionAborted | UnexpectedEof | BrokenPipe
        ),
        _ => false,
    }
}
