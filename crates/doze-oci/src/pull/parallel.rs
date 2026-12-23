//! A pull whose blobs are fetched by a few threads at once: the pull takes about as long as its slowest blob
//! rather than the sum of them all. The config goes first (it is small), then the layers that are not in the store
//! yet, largest first (the largest decides when the pull ends, so it must not start last).
//!
//! Progress is still reported on the caller's thread, and a layer is reported fetched (or cached) only once every
//! layer below it is: a caller that converts layers as they arrive (each needs those below it) can convert while
//! the rest are still downloading.

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::sync::{Mutex, PoisonError};

use doze_fs::fs::Fs;

use super::{Authorization, Progress, Pulled, Puller, Transport, check, http};
use crate::digest::Digest;
use crate::error::Error;
use crate::manifest::{ImageManifest, MAX_CONFIG_BYTES};
use crate::platform::Platform;
use crate::reference::Reference;

/// What one worker does next.
#[derive(Clone, Copy)]
enum Job {
    Config,
    Layer(usize),
}

/// What a worker says.
enum Said {
    Fetching(usize),
    Done(Option<usize>, Result<(), Error>),
}

impl<T: Transport + Sync, F: Fs + Sync> Puller<'_, T, F> {
    /// [`Puller::pull`], with up to `workers` blobs fetched at once (Docker fetches three).
    ///
    /// # Errors
    /// As [`Puller::pull`]; the first error stops the workers taking more and ends the downloads in flight, and what was
    /// fetched whole stays.
    pub fn pull_parallel(
        &mut self,
        reference: &Reference,
        platform: &Platform,
        workers: usize,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Pulled, Error> {
        let (top, manifest_digest, manifest) = self.resolve(reference, platform)?;
        if let Some(tap) = self.tap {
            tap.resolved(&manifest);
        }
        progress(Progress::Resolved {
            layers: manifest.layers.len(),
            bytes: manifest.total_size(),
        });
        let mut cached = Vec::with_capacity(manifest.layers.len());
        for layer in &manifest.layers {
            cached.push(self.store.size(&layer.digest)? == Some(layer.size));
        }
        let mut jobs = VecDeque::new();
        if self.store.size(&manifest.config.digest)?.is_none() {
            jobs.push_back(Job::Config);
        }
        let mut missing: Vec<usize> = (0..manifest.layers.len())
            .filter(|i| !cached.get(*i).copied().unwrap_or(true))
            .collect();
        missing.sort_by_key(|i| Reverse(manifest.layers.get(*i).map_or(0, |l| l.size)));
        jobs.extend(missing.into_iter().map(Job::Layer));
        let known = Mutex::new(self.authorization.take());
        let fetched = self.fetch_all(
            reference, &manifest, jobs, workers, &known, &cached, progress,
        );
        self.authorization = known.into_inner().unwrap_or_else(PoisonError::into_inner);
        fetched?;
        let config = self.config(reference, &manifest)?;
        Ok(Pulled {
            top,
            manifest_digest,
            manifest,
            config,
        })
    }

    /// Runs the workers over `jobs`, and reports layers in order as they become whole.
    #[allow(clippy::too_many_arguments)] // WHY: one pull's state, passed down once from `pull_parallel`
    fn fetch_all(
        &self,
        reference: &Reference,
        manifest: &ImageManifest,
        jobs: VecDeque<Job>,
        workers: usize,
        known: &Authorization,
        cached: &[bool],
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), Error> {
        let jobs = Mutex::new(jobs);
        self.lost.store(false, Ordering::Relaxed);
        let (tx, rx) = channel::<Said>();
        let mut done: Vec<bool> = cached.to_vec();
        let mut next = 0;
        let mut first_error = None;
        std::thread::scope(|scope| {
            for _ in 0..workers.max(1) {
                let tx = tx.clone();
                let jobs = &jobs;
                scope.spawn(move || {
                    while !self.halted() {
                        let job = jobs
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .pop_front();
                        let Some(job) = job else { break };
                        let result = match job {
                            Job::Config => self
                                .fetch_config(reference, &manifest.config.digest, known)
                                .map(|_| ()),
                            Job::Layer(i) => {
                                let _ = tx.send(Said::Fetching(i));
                                match manifest.layers.get(i) {
                                    Some(layer) => self.fetch_layer(reference, layer, known),
                                    None => Ok(()),
                                }
                            }
                        };
                        let index = match job {
                            Job::Config => None,
                            Job::Layer(i) => Some(i),
                        };
                        let _ = tx.send(Said::Done(index, result));
                    }
                });
            }
            drop(tx);
            report_in_order(manifest, cached, &done, &mut next, progress);
            for said in rx {
                match said {
                    Said::Fetching(i) => {
                        if let Some(layer) = manifest.layers.get(i) {
                            progress(Progress::Fetching(layer.digest.clone(), layer.size));
                        }
                    }
                    Said::Done(_, Err(e)) => {
                        // The pull is lost: the downloads still in flight end at their next read.
                        self.lost.store(true, Ordering::Relaxed);
                        first_error.get_or_insert(e);
                    }
                    Said::Done(index, Ok(())) => {
                        if let Some(slot) = index.and_then(|i| done.get_mut(i)) {
                            *slot = true;
                        }
                        if first_error.is_none() {
                            report_in_order(manifest, cached, &done, &mut next, progress);
                        }
                    }
                }
            }
        });
        self.lost.store(false, Ordering::Relaxed);
        match first_error {
            Some(e) => Err(e),
            // Told to stop between two blobs: no download failed, and not everything was fetched.
            None if self.told_to_stop() => Err(Error::stopped()),
            None => Ok(()),
        }
    }

    /// The config into the store.
    fn fetch_config(
        &self,
        reference: &Reference,
        digest: &Digest,
        known: &Authorization,
    ) -> Result<Vec<u8>, Error> {
        let mut response = self.get_shared(reference, &format!("/blobs/{digest}"), None, known)?;
        let bytes = http::read_capped(&mut response.body, "image config", MAX_CONFIG_BYTES)?;
        check(digest, &bytes)?;
        self.store.put_from(&bytes[..], Some(digest), None)?;
        Ok(bytes)
    }
}

/// Reports every layer from `next` on that is whole and has every layer below it whole.
fn report_in_order(
    manifest: &ImageManifest,
    cached: &[bool],
    done: &[bool],
    next: &mut usize,
    progress: &mut dyn FnMut(Progress),
) {
    while let (Some(true), Some(layer)) = (done.get(*next).copied(), manifest.layers.get(*next)) {
        let digest = layer.digest.clone();
        let was_here = cached.get(*next).copied().unwrap_or(false);
        progress(if was_here {
            Progress::Cached(digest)
        } else {
            Progress::Fetched(digest)
        });
        *next += 1;
    }
}
