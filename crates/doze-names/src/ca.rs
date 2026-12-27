//! The doze certificate authority: one per machine under `<home>/ca`, made the first time a name needs https (or by
//! the one-password setup that trusts it) and trusted once by the person. The front door mints a short-lived certificate per domain on the first handshake that
//! asks and keeps it beside the root. The key never leaves the folder; a copy lets whoever has it forge only this
//! machine's own names, the risk mkcert and OrbStack take too. Rotation makes a new one.
//!
//! The folder is shared with Go programs, so its files are Go's: `root.crt` and `root.key` (P-256, the key as SEC1
//! "EC PRIVATE KEY", which is what Go's `ParseECPrivateKey` reads), `certs/<domain>.{crt,key}`, `previous/<fp>.crt`
//! and `previous.json`. `certs/under/` is Rust's own: the leaves of names under a registered one, kept to a bound.

use crate::Error;
use p256::ecdsa::{DerSignature, SigningKey};
use p256::elliptic_curve::Generate;
use p256::pkcs8::LineEnding;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use x509_cert::Certificate;
use x509_cert::builder::{Builder, CertificateBuilder};
use x509_cert::der::{Decode, DecodePem, Encode, EncodePem};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::SubjectPublicKeyInfo;
use x509_cert::time::{Time, Validity};

pub use crate::ca_under::UNDER_CAP;

pub(crate) const ROOT_CRT: &str = crate::ROOT_FILE;
pub(crate) const ROOT_KEY: &str = "root.key";
pub(crate) const CERTS: &str = "certs";
/// Under `certs/`: the leaves of names under a registered one (Go's programs never look there).
pub(crate) const UNDER: &str = "under";
const PREVIOUS_DIR: &str = "previous";
const PREVIOUS_FILE: &str = "previous.json";
const CA_LIFE: Duration = Duration::from_secs(10 * 365 * 86_400);
pub(crate) const LEAF_LIFE: Duration = Duration::from_secs(30 * 86_400);
const LEAF_RENEW: Duration = Duration::from_secs(7 * 86_400);

/// The authority's folder under a doze home.
pub fn ca_dir(home: &Path) -> PathBuf {
    home.join(crate::CA_DIR)
}

/// The root certificate's file in an authority's folder, whether or not it is made yet.
pub fn root_file(dir: &Path) -> PathBuf {
    dir.join(ROOT_CRT)
}

pub(crate) fn ca_err(what: impl std::fmt::Display) -> Error {
    Error::Ca(what.to_string())
}

/// A minted leaf: its certificate (DER), its key (SEC1 DER) and when it stops being served.
#[derive(Debug)]
pub struct Leaf {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
    pub not_after: SystemTime,
}

impl Leaf {
    pub(crate) fn fresh(&self) -> bool {
        SystemTime::now() + LEAF_RENEW < self.not_after
    }
}

/// The machine's authority, loaded or made.
#[derive(Debug)]
pub struct Ca {
    pub(crate) dir: PathBuf,
    root_der: Vec<u8>,
    pub(crate) root: Certificate,
    pub(crate) key: SigningKey,
    previous: Vec<String>,
    pub(crate) leaves: Mutex<HashMap<String, Arc<Leaf>>>,
    /// Leaves for names under a registered one, bounded ([`UNDER_CAP`]).
    pub(crate) under: Mutex<crate::ca_under::Under>,
}

pub(crate) fn random_serial() -> Result<SerialNumber, Error> {
    let mut b = [0u8; 15];
    getrandom::fill(&mut b).map_err(ca_err)?;
    if let Some(first) = b.first_mut() {
        *first &= 0x7f; // positive
    }
    SerialNumber::new(&b).map_err(ca_err)
}

pub(crate) fn validity(life: Duration) -> Result<Validity, Error> {
    let now = SystemTime::now();
    let from = Time::try_from(now - Duration::from_secs(3600)).map_err(ca_err)?;
    let to = Time::try_from(now + life).map_err(ca_err)?;
    Ok(Validity::new(from, to))
}

pub(crate) fn write_atomic(path: &Path, data: &[u8], private: bool) -> Result<(), Error> {
    doze_os::guard::real_home_write(path, "write a doze file");
    // The temporary name is this process's own, so two writers never rename each other's half-written copy.
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("tmp.{}.{nanos}", std::process::id()));
    if private {
        doze_os::fs::write_private(&tmp, data)?
    } else {
        std::fs::write(&tmp, data)?
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::Io(e)
    })
}

impl Ca {
    /// The authority under `dir`, made when there is none. Two programs starting together on a fresh home make one
    /// between them (creation is under a lock; the loser loads what the winner wrote). A file that is there but
    /// cannot be read is an error, never silently replaced: the keychain may trust it.
    pub fn load_or_create(dir: &Path) -> Result<Ca, Error> {
        if let Some(ca) = Ca::probe(dir)? {
            if let Some(home) = dir.parent() {
                crate::known_homes::remember(home);
            }
            return Ok(ca);
        }
        doze_os::guard::real_home_write(dir, "make the certificate authority");
        doze_os::fs::private_dir(dir)?;
        let _lock = doze_os::fs::lock(&dir.join(".lock"))?;
        // Under the lock already: the plain look (`probe` would wait on the lock this process holds).
        if let Some(ca) = Ca::probe_once(dir)? {
            return Ok(ca);
        }
        let ca = Ca::create(dir, read_previous(dir))?;
        crate::ca_history::record(dir, "create", &format!("fp={}", ca.fingerprint()));
        if let Some(home) = dir.parent() {
            crate::known_homes::remember(home);
        }
        Ok(ca)
    }

    /// The authority under `dir` without making one: `None` when there is none, an error when one is there and
    /// cannot be used (unreadable, or expiring within a leaf's life), which `doze trust --rotate` fixes.
    ///
    /// One of the pair without the other is an authority being made (or rotated) by another process, which writes
    /// both under the folder's lock: the look is made again under that lock, once the writer is done, rather than
    /// calling a half-written authority broken.
    pub fn probe(dir: &Path) -> Result<Option<Ca>, Error> {
        let (crt, key) = (dir.join(ROOT_CRT), dir.join(ROOT_KEY));
        let lock = dir.join(".lock");
        if crt.exists() != key.exists() && lock.exists() {
            let _held = doze_os::fs::lock(&lock)?;
            return Ca::probe_once(dir);
        }
        Ca::probe_once(dir)
    }

    fn probe_once(dir: &Path) -> Result<Option<Ca>, Error> {
        let (crt, key) = (
            std::fs::read_to_string(dir.join(ROOT_CRT)),
            std::fs::read_to_string(dir.join(ROOT_KEY)),
        );
        let missing = |r: &std::io::Result<String>| matches!(r, Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        if missing(&crt) && missing(&key) {
            return Ok(None);
        }
        let (crt, key) = (crt?, key?);
        let fix = "doze trust --rotate makes a new authority";
        let root = Certificate::from_pem(crt.as_bytes())
            .map_err(|e| ca_err(format!("{}: {e} ({fix})", dir.display())))?;
        let secret = p256::SecretKey::from_sec1_pem(&key)
            .map_err(|e| ca_err(format!("{}: the key: {e} ({fix})", dir.display())))?;
        let not_after = root.tbs_certificate().validity().not_after.to_system_time();
        if SystemTime::now() + LEAF_LIFE >= not_after {
            return Err(ca_err(format!(
                "the authority in {} expires soon: {fix}",
                dir.display()
            )));
        }
        let root_der = root.to_der().map_err(ca_err)?;
        Ok(Some(Ca {
            dir: dir.to_path_buf(),
            root_der,
            root,
            key: SigningKey::from(secret),
            previous: read_previous(dir),
            leaves: Mutex::new(HashMap::new()),
            under: Mutex::default(),
        }))
    }

    fn create(dir: &Path, previous: Vec<String>) -> Result<Ca, Error> {
        let key = SigningKey::from(p256::SecretKey::generate());
        let host = crate::ca_cert::hostname();
        let date = crate::ca_cert::today();
        let subject = Name::from_str(&format!(
            "CN=doze local CA · {} · {date},O=doze",
            host.trim_end_matches(".local")
        ))
        .map_err(ca_err)?;
        let spki = SubjectPublicKeyInfo::from_key(key.verifying_key()).map_err(ca_err)?;
        let profile = crate::ca_cert::Profile::root(subject);
        let builder = CertificateBuilder::new(profile, random_serial()?, validity(CA_LIFE)?, spki)
            .map_err(ca_err)?;
        let root = builder.build::<_, DerSignature>(&key).map_err(ca_err)?;
        let key_pem = p256::SecretKey::from(&key)
            .to_sec1_pem(LineEnding::LF)
            .map_err(ca_err)?;
        let root_pem = root.to_pem(LineEnding::LF).map_err(ca_err)?;
        doze_os::fs::create_private(&dir.join(CERTS))?;
        write_atomic(&dir.join(ROOT_KEY), key_pem.as_bytes(), true)?;
        write_atomic(&dir.join(ROOT_CRT), root_pem.as_bytes(), false)?;
        // Leaves of an older authority are no good now.
        for e in std::fs::read_dir(dir.join(CERTS))?.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
        let _ = std::fs::remove_dir_all(dir.join(CERTS).join(UNDER));
        let root_der = root.to_der().map_err(ca_err)?;
        let leaves = Mutex::new(HashMap::new());
        Ok(Ca {
            dir: dir.to_path_buf(),
            root_der,
            root,
            key,
            previous,
            leaves,
            under: Mutex::default(),
        })
    }

    /// Replaces the authority with a new one; everything minted before is dropped. The old root is kept under
    /// `previous/` with its fingerprint remembered, so the next trust prompt can stop trusting it. Works on a root
    /// that cannot be read, which is when it is needed.
    ///
    /// Only this home's own roots are remembered: its root file when it still parses, and the fingerprints it kept.
    /// Go's `RotateCA` also took every doze root the System keychain held when the old root could not be read, and so
    /// did this, until a rotation in a fresh or broken home was found to untrust another home's root in use (every
    /// root is named "doze local CA"). A root of this home that nobody can name any more stays until it is removed by
    /// hand; another home's never goes.
    pub fn rotate(dir: &Path) -> Result<Ca, Error> {
        doze_os::guard::real_home_write(dir, "rotate the certificate authority");
        let mut previous = read_previous(dir);
        if let Ok(pem) = std::fs::read_to_string(dir.join(ROOT_CRT))
            && let Ok(old) = Certificate::from_pem(pem.as_bytes())
            && let Ok(der) = old.to_der()
        {
            let fp = hex::encode(Sha256::digest(&der));
            doze_os::fs::create_private(&dir.join(PREVIOUS_DIR))?;
            write_atomic(
                &dir.join(PREVIOUS_DIR).join(format!("{fp}.crt")),
                pem.as_bytes(),
                false,
            )?;
            if !previous.contains(&fp) {
                previous.push(fp);
            }
        }
        doze_os::fs::private_dir(dir)?;
        let _lock = doze_os::fs::lock(&dir.join(".lock"))?;
        let ca = Ca::create(dir, previous)?;
        write_previous(dir, &ca.previous)?;
        if let Some(home) = dir.parent() {
            crate::known_homes::remember(home);
        }
        crate::ca_history::record(
            dir,
            "rotate",
            &format!("fp={} previous={}", ca.fingerprint(), ca.previous.join(",")),
        );
        Ok(ca)
    }

    /// The root certificate (PEM): for trusting, and for `SSL_CERT_FILE` and the like.
    pub fn root_path(&self) -> PathBuf {
        self.dir.join(ROOT_CRT)
    }

    /// The root certificate's DER.
    pub fn root_der(&self) -> &[u8] {
        &self.root_der
    }

    /// SHA-256 of the root, hex: how trust stores name it.
    pub fn fingerprint(&self) -> String {
        hex::encode(Sha256::digest(&self.root_der))
    }

    /// Roots rotated out that may still be trusted on the machine, until a prompt removes them.
    pub fn previous(&self) -> &[String] {
        &self.previous
    }

    /// Where a rotated-out root is kept, for the admin trust store's removal.
    pub fn previous_path(&self, fp: &str) -> PathBuf {
        previous_file(&self.dir, fp)
    }

    /// The folder the authority lives in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The root's common name, which is how stores list it.
    pub fn common_name(&self) -> String {
        crate::bundle::common_name(&self.root).unwrap_or_default()
    }

    /// When the root expires, as a date.
    pub fn expires(&self) -> String {
        let t = self
            .root
            .tbs_certificate()
            .validity()
            .not_after
            .to_date_time();
        format!("{:04}-{:02}-{:02}", t.year(), t.month(), t.day())
    }

    /// When the root became valid, to the minute (UTC): two roots made the same day share a common name, and this
    /// tells them apart.
    pub fn valid_from(&self) -> String {
        valid_from(&self.root)
    }

    /// Drops the rotated-out roots the machine no longer trusts, and their files: after a prompt removed them.
    pub fn forget_untrusted_previous(&mut self) -> Result<(), Error> {
        let (keep, gone): (Vec<String>, Vec<String>) = std::mem::take(&mut self.previous)
            .into_iter()
            .partition(|fp| crate::trust_store::fingerprint_trusted(Some(self), fp));
        for fp in gone {
            let _ = std::fs::remove_file(self.previous_path(&fp));
        }
        self.previous = keep;
        write_previous(&self.dir, &self.previous)
    }
}

/// Writes `previous.json`, or removes it when nothing is left to untrust.
fn write_previous(dir: &Path, fps: &[String]) -> Result<(), Error> {
    if fps.is_empty() {
        return match std::fs::remove_file(dir.join(PREVIOUS_FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string(fps).map_err(std::io::Error::other)?;
    write_atomic(&dir.join(PREVIOUS_FILE), text.as_bytes(), false)
}

/// Where the authority in `dir` keeps the root `fp` that it rotated out.
pub(crate) fn previous_file(dir: &Path, fp: &str) -> PathBuf {
    dir.join(PREVIOUS_DIR).join(format!("{fp}.crt"))
}

/// Whether the list of rotated-out roots is there and cannot be read.
pub(crate) fn previous_unread(dir: &Path) -> bool {
    match std::fs::read(dir.join(PREVIOUS_FILE)) {
        Ok(text) => serde_json::from_slice::<Vec<String>>(&text).is_err(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// The fingerprints of roots rotated out, from `previous.json`.
pub(crate) fn read_previous(dir: &Path) -> Vec<String> {
    fingerprints(&std::fs::read(dir.join(PREVIOUS_FILE)).unwrap_or_default())
}

/// What `previous.json` says; anything that is not a fingerprint is dropped (the file is the person's to edit, and what
/// it holds reaches a privileged script).
fn fingerprints(previous: &[u8]) -> Vec<String> {
    let fps: Vec<String> = serde_json::from_slice(previous).unwrap_or_default();
    fps.into_iter()
        .filter(|fp| crate::trust_store::valid_fingerprint(fp))
        .map(|fp| fp.to_ascii_lowercase())
        .collect()
}

/// Every root a home's authority stands for: its current root (when its file parses, key or not) and the ones it
/// rotated out and still remembers. A root with one of these fingerprints is never another home's leftover.
///
/// # Errors
/// A file of the authority is there and cannot be read: which roots are this home's is not known.
pub fn home_fingerprints(home: &Path) -> Result<Vec<String>, crate::unread::Unread> {
    let dir = ca_dir(home);
    let read = |what, file| crate::unread::read(what, &dir.join(file));
    let mut out: Vec<String> = read("the certificate of a doze home", ROOT_CRT)?
        .and_then(|pem| crate::trust_store::pem_fingerprint(&String::from_utf8_lossy(&pem)))
        .into_iter()
        .collect();
    let previous = read(
        "the list of a doze home's earlier certificates",
        PREVIOUS_FILE,
    )?;
    for fp in fingerprints(&previous.unwrap_or_default()) {
        if !out.contains(&fp) {
            out.push(fp);
        }
    }
    Ok(out)
}

/// When a certificate became valid, to the minute: `2026-11-28 13:02 UTC`.
pub fn valid_from(cert: &Certificate) -> String {
    let t = cert.tbs_certificate().validity().not_before.to_date_time();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} UTC",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minutes()
    )
}

/// A leaf's certificate in DER, from PEM (for the front door's own-files case and tests).
pub fn cert_der_from_pem(pem: &str) -> Option<Vec<u8>> {
    Certificate::from_pem(pem.as_bytes()).ok()?.to_der().ok()
}

/// The not-after of a DER certificate.
pub fn not_after(der: &[u8]) -> Option<SystemTime> {
    Some(
        Certificate::from_der(der)
            .ok()?
            .tbs_certificate()
            .validity()
            .not_after
            .to_system_time(),
    )
}
