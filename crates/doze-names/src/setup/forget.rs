//! Forgetting an earlier doze certificate (`doze trust --forget <sha256>`, and the same part of `doze doctor --fix`):
//! a root doze made, still trusted in the System keychain, whose key no doze home here has any more
//! ([`crate::trust_store::orphaned_roots`]). Nothing will use it again, and while it is trusted whoever holds its key
//! could sign any name for this Mac, so it is removed: its trust settings as the person, through macOS's own dialog,
//! then the certificate itself as root, under the one prompt.
//!
//! What is never removed: a root any doze home here stands for (the certificate in use, a rotated-out one a home still
//! remembers, another home's), and a certificate that only borrows doze's name ([`crate::trust_store::doze_made`]).
//! A fingerprint is chosen from what the keychain holds now, never taken on trust from the command line.
//!
//! macOS removes a trust setting by the certificate's file, so each one removed is first written, as the person, under
//! the doze home ([`write_files`], after the dry run and before the script), checked by its bytes in the script, and
//! the folder goes after the run ([`remove_files`]).

use super::trust_scripts::{Lines, file_sha256, same_file};
use super::{Os, Plan, shell_quote};
use crate::trust_store::{Orphan, SYSTEM_KEYCHAIN, valid_fingerprint};
use std::path::{Path, PathBuf};

/// The shortest fingerprint prefix taken: shorter could name the wrong certificate by chance.
pub const MIN_PREFIX: usize = 8;

/// What `doze trust --forget <fingerprint>` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chosen {
    /// The earlier certificates to remove (one, by its fingerprint or a prefix of it).
    These(Vec<Orphan>),
    /// No earlier doze certificate with that fingerprint is trusted here: nothing to do (already removed, say).
    Gone,
    /// A root a doze home here stands for: never removed (`doze trust --rotate` replaces the one in use).
    InUse,
    /// A certificate under doze's name that doze did not make: never touched.
    NotDoze,
    /// The prefix names more than one: the whole fingerprint is needed.
    Ambiguous(usize),
    /// Not a SHA-256 in hex, or shorter than [`MIN_PREFIX`].
    NotAFingerprint,
}

/// Which certificates `asked` names, given the leftovers, every live home's roots and the lookalikes. A live root is
/// looked at first, so nothing that names one can ever reach a plan.
pub fn choose(asked: &str, orphans: &[Orphan], live: &[String], lookalikes: &[String]) -> Chosen {
    let asked = asked.trim().to_ascii_lowercase();
    if asked.len() < MIN_PREFIX || asked.len() > 64 || !asked.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Chosen::NotAFingerprint;
    }
    let names = |fp: &str| fp.to_ascii_lowercase().starts_with(&asked);
    if live.iter().any(|fp| names(fp)) {
        return Chosen::InUse;
    }
    if lookalikes.iter().any(|fp| names(fp)) {
        return Chosen::NotDoze;
    }
    let these: Vec<Orphan> = orphans
        .iter()
        .filter(|o| names(&o.fingerprint))
        .cloned()
        .collect();
    match these.len() {
        0 => Chosen::Gone,
        1 => Chosen::These(these),
        n => Chosen::Ambiguous(n),
    }
}

/// Where the certificates a removal names are written for macOS (it removes a trust setting by file).
pub fn files_dir(home: &Path) -> PathBuf {
    home.join("forget")
}

fn file_of(dir: &Path, o: &Orphan) -> PathBuf {
    dir.join(format!("{}.crt", o.fingerprint))
}

/// Writes each certificate's file, as the person, for the script to name: after the dry run, before the run.
///
/// # Errors
/// When the folder or a file cannot be written.
pub fn write_files(home: &Path, orphans: &[Orphan]) -> Result<(), crate::Error> {
    let dir = files_dir(home);
    doze_os::guard::real_home_write(&dir, "write a certificate to remove");
    doze_os::fs::create_private(&dir)?;
    for o in orphans {
        std::fs::write(file_of(&dir, o), o.pem.as_bytes())?;
    }
    Ok(())
}

/// Removes the files [`write_files`] wrote, once the run is over (whatever it came to).
pub fn remove_files(home: &Path) {
    let _ = std::fs::remove_dir_all(files_dir(home));
}

/// What the plan says it does.
pub fn words(orphans: &[Orphan]) -> String {
    let which: Vec<String> = orphans
        .iter()
        .map(|o| format!("{}, valid from {}", o.common_name, o.valid_from))
        .collect();
    let n = orphans.len();
    format!(
        "remove {} earlier doze certificate{} whose key is gone from every doze home here ({}): stop trusting it and \
         delete it from the System keychain",
        if n == 1 {
            "an".to_owned()
        } else {
            n.to_string()
        },
        if n == 1 { "" } else { "s" },
        which.join("; ")
    )
}

/// The script that removes `orphans` (macOS only; `None` elsewhere or with none). `home` is where [`write_files`]
/// writes their files.
pub fn plan(os: Os, home: &Path, orphans: &[Orphan]) -> Option<Plan> {
    if os != Os::Mac {
        return None;
    }
    let dir = files_dir(home);
    let lines: Vec<Lines> = orphans
        .iter()
        .filter(|o| valid_fingerprint(&o.fingerprint))
        .map(|o| lines(&file_of(&dir, o), o))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let what = [words(orphans)];
    super::trust::plan(os, &what, lines)
}

/// One certificate: as the person, its file checked by its bytes and its admin, then its user trust setting removed
/// (each only while macOS still trusts it, so no dialog asks for nothing); as root, the certificate deleted by its
/// fingerprint.
fn lines(file: &Path, o: &Orphan) -> Lines {
    use sha2::{Digest, Sha256};
    let f = file.display().to_string();
    let sha = file_sha256(file).unwrap_or_else(|| hex::encode(Sha256::digest(o.pem.as_bytes())));
    Lines {
        before: format!(
            "{}\n{}\n{}",
            same_file(&f, &sha),
            remove_trust(&f, true),
            remove_trust(&f, false)
        ),
        root: format!(
            "security delete-certificate -Z {} {SYSTEM_KEYCHAIN} 2>/dev/null || true",
            shell_quote(&o.fingerprint)
        ),
        user: String::new(),
    }
}

/// A trust setting removed by file, in the admin (`-d`) or the person's own domain; "not found" is let pass, and a
/// cancelled or refused dialog stops the script.
fn remove_trust(file: &str, admin: bool) -> String {
    let q = shell_quote(file);
    let d = if admin { "-d " } else { "" };
    format!(
        "if security verify-cert -L -l -q -p basic -c {q} >/dev/null 2>&1; then\n  \
         said=$(security remove-trusted-cert {d}{q} 2>&1) || case \"$said\" in\n    \
         *'could not be found'*) ;;\n    *) printf '%s\\n' \"$said\" >&2; exit 1 ;;\n  esac\nfi"
    )
}

#[cfg(test)]
#[path = "forget_tests.rs"]
mod tests;
