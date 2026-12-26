//! A stand-in for macOS's System keychain and trust settings, in memory, for one test thread (feature `fake-store`):
//! while one is installed, every question [`super`] asks the machine (is this root trusted, which doze roots does the
//! keychain hold) is answered from it, on every system, and nothing asks the real `security`. A plan's scripts can be
//! applied to it ([`Store::apply`]): the `security` lines doze writes change it as macOS would, so a test can run a
//! plan, plan again, and see that nothing is ever done twice.

use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

/// The keychain and its trust settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Store {
    /// The certificates in the System keychain (PEM).
    pub certs: Vec<String>,
    /// Fingerprints with an admin trust setting (`add-trusted-cert -d`).
    pub admin: BTreeSet<String>,
    /// Fingerprints with a user trust setting (`add-trusted-cert` without `-d`).
    pub user: BTreeSet<String>,
    /// The keychain cannot be read.
    pub silent: bool,
    /// macOS's own dialogs raised (each trust setting added or removed).
    pub dialogs: usize,
    /// Certificates added to the keychain.
    pub adds: usize,
    /// Every `security` line applied, as written.
    pub ran: Vec<String>,
}

thread_local! {
    static FAKE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

/// Answers this thread's questions from `store` until [`take`].
pub fn install(store: Store) {
    FAKE.with(|f| *f.borrow_mut() = Some(store));
}

/// The store, no longer answering.
pub fn take() -> Option<Store> {
    FAKE.with(|f| f.borrow_mut().take())
}

/// Whether a store answers on this thread.
pub fn active() -> bool {
    FAKE.with(|f| f.borrow().is_some())
}

/// `f` on the installed store; `None` when there is none.
pub fn with<R>(f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    FAKE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// The SHA-256 of a PEM certificate's DER, lowercase hex.
pub fn fingerprint(pem: &str) -> Option<String> {
    super::pem_fingerprint(pem)
}

fn file_fingerprint(file: &Path) -> Option<String> {
    fingerprint(&std::fs::read_to_string(file).ok()?)
}

impl Store {
    /// Whether macOS trusts the root with fingerprint `fp` (either domain's setting makes it an anchor).
    pub fn trusted(&self, fp: &str) -> bool {
        self.admin.contains(fp) || self.user.contains(fp)
    }

    /// The fingerprints of the keychain's certificates.
    pub fn held(&self) -> Vec<String> {
        self.certs.iter().filter_map(|p| fingerprint(p)).collect()
    }

    /// Whether the root in `file` is trusted (what `security verify-cert -c file` answers).
    pub fn file_trusted(&self, file: &Path) -> bool {
        file_fingerprint(file).is_some_and(|fp| self.trusted(&fp))
    }

    /// Runs the `security` lines of a script doze wrote, as macOS would: a refusal (a certificate added twice, a file
    /// changed since it was planned) stops it, as `set -e` does.
    ///
    /// # Errors
    /// What `security` (or the script's own check) would have said.
    pub fn apply(&mut self, script: &str) -> Result<(), String> {
        let mut skip = 0usize;
        for line in script.lines().map(str::trim) {
            if skip > 0 {
                if line.starts_with("if ") {
                    skip += 1;
                } else if line == "fi" {
                    skip -= 1;
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("if security verify-cert") {
                let w = words(rest);
                let file = w.iter().skip_while(|x| *x != "-c").nth(1);
                if !file.is_some_and(|f| self.file_trusted(Path::new(f))) {
                    skip = 1;
                }
                continue;
            }
            if line.starts_with("[ \"$(") && line.contains("shasum") {
                self.same_file(line)?;
                continue;
            }
            let mut at = line;
            while let Some(i) = at.find("security ") {
                let rest = at.get(i + "security ".len()..).unwrap_or_default();
                self.security(&words(rest))?;
                at = rest;
            }
        }
        Ok(())
    }

    fn same_file(&self, line: &str) -> Result<(), String> {
        let word = |after: &str| {
            line.split_once(after).and_then(|(_, rest)| {
                words(rest.split(';').next().unwrap_or_default())
                    .into_iter()
                    .next()
            })
        };
        let path = word("shasum -a 256 ");
        let sha = word(")\" = ");
        let (Some(path), Some(sha)) = (path, sha) else {
            return Err(format!("unreadable check: {line}"));
        };
        let have = std::fs::read(&path)
            .map(|b| hex::encode(Sha256::digest(b)))
            .unwrap_or_default();
        if have == sha {
            Ok(())
        } else {
            Err(format!("doze: {path} changed since it was planned"))
        }
    }

    fn security(&mut self, w: &[String]) -> Result<(), String> {
        let Some((verb, args)) = w.split_first() else {
            return Ok(());
        };
        self.ran.push(w.join(" "));
        let last = args.last().map(String::as_str).unwrap_or_default();
        match verb.as_str() {
            "add-certificates" => {
                let pem = std::fs::read_to_string(last).map_err(|e| format!("{last}: {e}"))?;
                let fp = fingerprint(&pem).ok_or_else(|| format!("{last}: not a certificate"))?;
                if self.held().contains(&fp) {
                    return Err("The specified item already exists in the keychain.".into());
                }
                self.certs.push(pem);
                self.adds += 1;
            }
            "add-trusted-cert" => {
                self.dialogs += 1;
                let fp = file_fingerprint(Path::new(last))
                    .ok_or_else(|| format!("{last}: not a certificate"))?;
                if args.iter().any(|a| a == "-d") {
                    self.admin.insert(fp);
                } else {
                    self.user.insert(fp);
                }
            }
            "remove-trusted-cert" => {
                self.dialogs += 1;
                if let Some(fp) = file_fingerprint(Path::new(last)) {
                    if args.iter().any(|a| a == "-d") {
                        self.admin.remove(&fp);
                    } else {
                        self.user.remove(&fp);
                    }
                }
            }
            "delete-certificate" => {
                let fp = args
                    .iter()
                    .skip_while(|a| *a != "-Z")
                    .nth(1)
                    .map(|f| f.to_ascii_lowercase())
                    .unwrap_or_default();
                self.certs
                    .retain(|p| fingerprint(p).as_deref() != Some(fp.as_str()));
                if args.iter().any(|a| a == "-t") {
                    self.user.remove(&fp);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// The shell words of `s` up to the first that ends the command (`||`, `;`, a redirection, a closing parenthesis), with
/// single and double quotes taken off (doze's scripts quote every path).
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '\\' => {
                escaped = true;
                started = true;
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            None => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    let end = out
        .iter()
        .position(|w| {
            w == "||" || w == "&&" || w.starts_with(';') || w.contains('>') || w.starts_with(')')
        })
        .unwrap_or(out.len());
    out.truncate(end);
    out
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn words_stop_where_the_command_does() {
        assert_eq!(
            words("delete-certificate -t -Z 'ab' /K 2>/dev/null || true"),
            ["delete-certificate", "-t", "-Z", "ab", "/K"]
        );
        assert_eq!(
            words("remove-trusted-cert -d '/a b'\\''c' 2>&1) || x"),
            ["remove-trusted-cert", "-d", "/a b'c"]
        );
    }
}
