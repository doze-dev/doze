//! Module builds from the signed registry (Go's `internal/modules`): which release a project runs, fetched, verified
//! and cached under `<home>/modules/<ns>/<name>/<version>-<triple>/`, and pinned in `doze.lock`.
//!
//! - A pin wins, so a moving channel cannot drift; its gates (the doze it needs, the engine majors) run offline, and a
//!   warm cache touches no network at all.
//! - With no pin, the newest release that fits ([`select::newest_that_fits`]) is taken and pinned.
//! - A pin to an older module protocol (a `doze.lock` written by the Go doze, protocol 1) is resolved again as if
//!   there were no pin, and the new pin replaces it: the Rust doze cannot run a protocol-1 module, and the lock is the
//!   project's to carry forward. A pin to a newer protocol says to update doze.
//! - When the registry cannot be reached and nothing is pinned, the newest build this machine has will do, unpinned.
//!   An index that is served and refused is no such case: that is an error.
//! - An index older than one this machine has seen chooses no version. A pinned one can still be downloaded by it: the
//!   lock says which, down to the checksum.

use crate::lock::{Lock, Pin};
use crate::registry::index::{Index, Release};
use crate::registry::select::{self, Fit, Here};
use crate::registry::served::{Failure, Served};
use crate::registry::source::Source;
use crate::registry::{self, FetchError, Wait};
use crate::verified::{self, Want};
use doze_module_proto::version;
use doze_order::{Keyed, Order};
use std::path::{Path, PathBuf};

/// The file beside a cached module build that names the protocol its verified release speaks.
pub const PROTOCOL_FILE: &str = ".doze-module-protocol";

/// Where module builds come from and where they are kept.
#[derive(Debug, Clone)]
pub struct Modules {
    pub registry: registry::Config,
    /// The doze home: builds are kept under `<home>/modules`.
    pub home: PathBuf,
    /// This machine's platform triple (`aarch64-apple-darwin`).
    pub triple: String,
    /// The module protocol this doze speaks.
    pub protocol: i64,
    /// This doze's version (`0.3.0`, or a development build).
    pub doze: String,
}

/// A module build ready to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// Its executable.
    pub exe: PathBuf,
    pub version: String,
    /// What a person should hear: a new pin, a pin replaced, the cache used offline.
    pub notes: Vec<String>,
}

impl Modules {
    fn here(&self) -> Here<'_> {
        Here {
            protocol: self.protocol,
            doze: &self.doze,
        }
    }

    /// The cache folder of one build. `version` must be [`crate::lock::plain`] (checked where it comes in: the lock,
    /// the index); a version that is not stays under the cache as one escaped component.
    pub fn content_dir(&self, src: &Source, version: &str) -> PathBuf {
        let version = if crate::lock::plain(version) {
            version.to_string()
        } else {
            version.replace(|c: char| !c.is_ascii_alphanumeric(), "_")
        };
        self.home
            .join("modules")
            .join(src.ns())
            .join(src.name())
            .join(format!("{version}-{}", self.triple))
    }

    /// The build of `src` for engine `majors`, pinned in `lock` (a new or replaced pin marks it dirty; the caller
    /// decides whether to save it: read commands never write the lock).
    pub fn resolve(
        &self,
        src: &Source,
        majors: &[String],
        lock: &mut Lock,
    ) -> Result<Resolved, String> {
        one_namespace(src)?;
        let key = src.to_string();
        if let Some(pin) = lock.modules.get(&key).cloned() {
            // No protocol recorded (Go omitted it when empty) is a Go-era pin too: resolved again.
            if pin.protocol >= self.protocol {
                return self.pinned(src, majors, &pin);
            }
            let mut r = self.fresh(src, majors, lock)?;
            r.notes.push(format!(
                "{key} {} (pinned in doze.lock) speaks module protocol {}; this doze speaks {}, so it now runs {}",
                pin.version, pin.protocol, self.protocol, r.version
            ));
            return Ok(r);
        }
        self.fresh(src, majors, lock)
    }

    /// `doze modules upgrade`: resolves `src` again ignoring its pin, and pins what it took. The version it was pinned
    /// to before, if any, and the new one.
    pub fn upgrade(
        &self,
        src: &Source,
        majors: &[String],
        lock: &mut Lock,
    ) -> Result<(Option<String>, Resolved), String> {
        one_namespace(src)?;
        let key = src.to_string();
        let old = lock.modules.get(&key).map(|p| p.version.clone());
        // An upgrade needs the registry: no offline fallback to the cache, which would report a move it did not make
        // (Go's `Upgrade` returns the index error). The index is fetched once.
        let got = self
            .newest_index(src, Wait::Long)
            .map_err(|f| said(src, &f))?;
        let mut fresh = Lock::default();
        let r = self.take_newest(src, majors, got, &mut fresh)?;
        if let Some(pin) = fresh.modules.remove(&key) {
            lock.record_module(&key, pin);
        }
        Ok((old, r))
    }

    /// Whether [`Modules::resolve`] of `src` takes the build that `lock` pins from this machine, with nothing downloaded.
    pub fn is_here(&self, src: &Source, lock: &Lock) -> bool {
        let pin = lock.modules.get(&src.to_string());
        pin.is_some_and(|pin| {
            pin.protocol >= self.protocol
                && crate::archive::has_files(&self.content_dir(src, &pin.version).join("bin"))
        })
    }

    fn pinned(&self, src: &Source, majors: &[String], pin: &Pin) -> Result<Resolved, String> {
        let key = src.to_string();
        let doze = self.doze.trim_start_matches('v');
        if version::released(&self.doze)
            && !pin.doze.is_empty()
            && version::compare(&pin.doze, doze).is_gt()
        {
            return Err(format!(
                "module {key} {} (pinned in doze.lock) needs doze {} or newer; this doze is {doze}. Update doze (in the app: Settings › About); the lock was written by a newer doze",
                pin.version, pin.doze
            ));
        }
        if pin.protocol > self.protocol {
            return Err(format!(
                "module {key} {} (pinned in doze.lock) speaks module protocol {}; this doze speaks {}. Update doze",
                pin.version, pin.protocol, self.protocol
            ));
        }
        if let Some(major) = majors
            .iter()
            .find(|m| !pin.engines.is_empty() && !pin.engines.contains(m))
        {
            return Err(needs_newer(src, major, pin));
        }
        let expected = pin.hashes.get(&self.triple).map(String::as_str);
        let content = self.content_dir(src, &pin.version);
        if crate::archive::has_files(&content.join("bin")) {
            let what = format!("module {key} {}", pin.version);
            let (bin, _) = verified::cached(&content, &what, expected)?;
            return self.ready(src, &pin.version, &bin, Vec::new());
        }
        let got = self.served(src, Wait::Long).map_err(|f| said(src, &f))?;
        let Some(rel) = got.index.releases.get(&pin.version) else {
            return Err(match got.older {
                Some(older) => said(src, &Failure::Older(older)),
                None => format!(
                    "module {key} {} (pinned in doze.lock) is no longer published — run 'doze modules upgrade {}'",
                    pin.version,
                    src.name()
                ),
            });
        };
        let bin = self.download(src, &pin.version, rel, expected, &got.from)?;
        self.ready(src, &pin.version, &bin, Vec::new())
    }

    fn fresh(&self, src: &Source, majors: &[String], lock: &mut Lock) -> Result<Resolved, String> {
        let key = src.to_string();
        let cached = self.newest_cached(src);
        let wait = if cached.is_some() {
            Wait::Short
        } else {
            Wait::Long
        };
        let got = match self.newest_index(src, wait) {
            Ok(got) => got,
            Err(f) if f.refused() => return Err(said(src, &f)),
            Err(f) => {
                let err = said(src, &f);
                let Some((v, bin)) = cached else {
                    return Err(err);
                };
                let note = format!(
                    "the registry can't be reached ({err}); using {key} {v} from this machine's cache, not pinned"
                );
                return self.ready(src, &v, &bin, vec![note]);
            }
        };
        self.take_newest(src, majors, got, lock)
    }

    /// The newest release in the index that fits, downloaded and pinned in `lock`.
    fn take_newest(
        &self,
        src: &Source,
        majors: &[String],
        Served {
            index: idx, from, ..
        }: Served,
        lock: &mut Lock,
    ) -> Result<Resolved, String> {
        let key = src.to_string();
        let version = match select::newest_that_fits(&idx, self.here(), majors) {
            Fit::Release(v) if crate::lock::plain(&v) => v,
            Fit::Release(v) => return Err(format!("module {key}: {v:?} is not a plain version")),
            other => return Err(self.no_fit(src, majors, &other)),
        };
        let rel = idx
            .releases
            .get(&version)
            .ok_or_else(|| format!("module {key} {version} is not in its index"))?;
        let bin = self.download(src, &version, rel, None, &from)?;
        let pin = Pin {
            version: version.clone(),
            protocol: rel.protocol,
            engines: rel.engines.clone(),
            hashes: rel
                .artifacts
                .iter()
                .map(|(t, a)| {
                    (
                        t.clone(),
                        format!("sha256:{}", a.sha256.to_ascii_lowercase()),
                    )
                })
                .keyed(),
            doze: rel.doze.clone(),
        };
        // "pinned … in doze.lock" is said by whoever saves the lock, once it is saved (Go logged it after `Save`).
        lock.record_module(&key, pin);
        self.ready(src, &version, &bin, Vec::new())
    }

    /// Why no release of `src` fits (Go's words: the doze it needs, the protocol, the engine majors).
    pub fn no_fit(&self, src: &Source, majors: &[String], fit: &Fit) -> String {
        let what = if majors.is_empty() {
            src.short()
        } else {
            format!("{} {}", src.short(), majors.join(", "))
        };
        match fit {
            Fit::NeedsDoze(need) => format!(
                "{what} needs doze {need} or newer; this doze is {}. Update doze (in the app: Settings › About), then run the command again",
                self.doze.trim_start_matches('v')
            ),
            Fit::Protocol { min, max } if *max > self.protocol => format!(
                "module {src} now speaks module protocol {max}; this doze speaks {}. Update doze (in the app: Settings › About)",
                self.protocol
            ),
            Fit::Protocol { min, max } => format!(
                "no release of module {src} speaks module protocol {} (its releases speak {min}–{max}); it has to be published for this doze",
                self.protocol
            ),
            // Go's `EngineSupportError`, which names the newest release and what it supports.
            Fit::Engines { latest, supported } => format!(
                "no release of {name} supports {name} {}; latest ({latest}) supports {}",
                majors.join(", "),
                supported.join(", "),
                name = src.name()
            ),
            Fit::Empty | Fit::Release(_) => format!("module {src} has no releases"),
        }
    }

    /// The module's signed index, verified with the registry key.
    pub fn index(&self, src: &Source) -> Result<Index, String> {
        self.newest_index(src, Wait::Long)
            .map(|got| got.index)
            .map_err(|f| said(src, &f))
    }

    /// The verified index and the registry base that served it (a relative artifact address is resolved there), an
    /// older one than this machine has seen included.
    fn served(&self, src: &Source, wait: Wait) -> Result<Served, Failure> {
        self.registry.index(&self.home, src, wait)
    }

    /// The same, for choosing a version from: an older one is refused.
    fn newest_index(&self, src: &Source, wait: Wait) -> Result<Served, Failure> {
        self.served(src, wait)?.newest()
    }

    /// Release `version` of `src` for this platform, from the verified index, downloaded and checked (against
    /// `expected`, a lock's `sha256:<hex>`, when given) into the cache; its `bin/`. For tests, the live registry's among
    /// them: a command goes through [`Modules::resolve`] or [`Modules::upgrade`].
    pub fn fetch(
        &self,
        src: &Source,
        version: &str,
        expected: Option<&str>,
    ) -> Result<PathBuf, String> {
        let got = self
            .newest_index(src, Wait::Long)
            .map_err(|f| said(src, &f))?;
        let rel = got
            .index
            .releases
            .get(version)
            .ok_or_else(|| format!("module {src} {version} is not published"))?;
        self.download(src, version, rel, expected, &got.from)
    }

    /// Downloads release `version`'s archive for this platform, checked against the lock's pin (else the index's
    /// checksum) and the registry's signature, into the cache.
    fn download(
        &self,
        src: &Source,
        version: &str,
        rel: &Release,
        expected: Option<&str>,
        from: &str,
    ) -> Result<PathBuf, String> {
        let art = rel
            .artifacts
            .get(&self.triple)
            .ok_or_else(|| format!("module {src} {version} has no artifact for {}", self.triple))?;
        let url = self.artifact_url(src, &art.url, from)?;
        let want = Want {
            manifest_sha: &art.sha256,
            sig: &art.sig,
            expected,
            key: Some(&self.registry.key),
        };
        let what = format!("module {src} {version} ({})", self.triple);
        let content = self.content_dir(src, version);
        let (bin, _) = verified::download(&url, &content, &what, &want)?;
        // The verified release's protocol, beside the build: the offline fallback takes only builds this doze speaks
        // (the Go doze shares this cache, and its builds speak protocol 1).
        std::fs::write(content.join(PROTOCOL_FILE), format!("{}\n", rel.protocol))
            .map_err(|e| format!("recording {what}: {e}"))?;
        Ok(bin)
    }

    /// An artifact's address: absolute as published, or relative to the module's folder on the registry base that
    /// served the index (`from`; the first base if none matches).
    /// A `file://` address is taken only from an index on this machine.
    fn artifact_url(&self, src: &Source, url: &str, from: &str) -> Result<String, String> {
        let served = self.registry.bases.iter().find(|b| b.name() == from);
        let base = served.or(self.registry.bases.first());
        if url.contains("://") {
            return match base {
                Some(registry::Base::Http(b)) => verified::local_only_from_local(url, b),
                _ => Ok(url.to_string()),
            };
        }
        let rel = src.file(url.trim_start_matches('/'));
        Ok(match base {
            Some(registry::Base::Http(b)) => format!("{}/{rel}", b.trim_end_matches('/')),
            Some(registry::Base::Dir(d)) => format!("file://{}", d.join(rel).display()),
            None => rel,
        })
    }

    /// The newest build of `src` this machine has for this platform.
    fn newest_cached(&self, src: &Source) -> Option<(String, PathBuf)> {
        let dir = self.home.join("modules").join(src.ns()).join(src.name());
        let suffix = format!("-{}", self.triple);
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let v = name.strip_suffix(&suffix)?.to_string();
                let bin = e.path().join("bin");
                let speaks = std::fs::read_to_string(e.path().join(PROTOCOL_FILE))
                    .is_ok_and(|p| p.trim() == self.protocol.to_string());
                (speaks && crate::archive::has_files(&bin)).then_some((v, bin))
            })
            .max_by(|a, b| version::compare(&a.0, &b.0))
    }

    fn ready(
        &self,
        src: &Source,
        version: &str,
        bin: &Path,
        notes: Vec<String>,
    ) -> Result<Resolved, String> {
        let exe = plugin_exe(bin, src.name())
            .ok_or_else(|| format!("module {src} {version} has no plugin executable"))?;
        Ok(Resolved {
            exe,
            version: version.into(),
            notes,
        })
    }
}

/// Why there is no index of `src` to use, in one line.
fn said(src: &Source, f: &Failure) -> String {
    let path = src.file("index.yaml");
    match f {
        Failure::Fetch(FetchError::Missing { from }) => {
            format!("module {src} is not published in the registry ({from} serves no index)")
        }
        Failure::Fetch(e) => format!("fetching module index {path}: {}", e.reasons()),
        Failure::Unreadable { why, .. } => format!("{path}: {why}"),
        refused => format!(
            "module index for {src} from {} is refused: {} — {}",
            refused.from().unwrap_or("the registry"),
            refused.why(),
            refused.fix()
        ),
    }
}

/// Why the release `pin` holds cannot run engine `major` of `src`, and what to do about it.
pub fn needs_newer(src: &Source, major: &str, pin: &Pin) -> String {
    format!(
        "{name} {major} needs a newer {src} module: pinned {} supports {} — run 'doze modules upgrade {name}'",
        pin.version,
        pin.engines.join(", "),
        name = src.name()
    )
}

/// Modules come from one registry, all under its `doze` namespace (Go's `nsManager`).
fn one_namespace(src: &Source) -> Result<(), String> {
    let ns = crate::registry::source::DEFAULT_NAMESPACE;
    if src.ns() == ns {
        Ok(())
    } else {
        Err(format!(
            "module namespace {:?}: doze has one registry, and its modules are all under {ns:?}",
            src.ns()
        ))
    }
}

/// The plugin in `bin`: `<name>-plugin` by convention (with `.exe` on Windows), else the first file there.
pub fn plugin_exe(bin: &Path, name: &str) -> Option<PathBuf> {
    for file in [format!("{name}-plugin"), format!("{name}-plugin.exe")] {
        let p = bin.join(file);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(bin)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.order();
    files.into_iter().next()
}

#[cfg(test)]
#[path = "modules_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "modules_gates_tests.rs"]
mod gates_tests;

#[cfg(test)]
#[path = "modules_index_tests.rs"]
mod index_tests;
