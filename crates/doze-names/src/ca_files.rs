//! Which files in an authority's folder doze wrote. Each is told by what it holds, for the folder is the person's own and
//! `ca` is a word others use: a key or a letter somebody put there is never doze's to delete.

use crate::ca::{CERTS, ROOT_CRT, ROOT_KEY, UNDER};
use crate::ca_history::HISTORY;
use crate::trust_store::{CA_COMMON_NAME, doze_made, valid_fingerprint};
use doze_os::fs::Whose;
use std::path::Path;
use x509_cert::Certificate;
use x509_cert::der::DecodePem as _;

/// Whose `at` is, which is the authority's folder `ca` or in it.
#[must_use]
pub fn whose(ca: &Path, at: &Path) -> Whose {
    let Ok(rel) = at.strip_prefix(ca) else {
        return Whose::Theirs;
    };
    let rel: Vec<String> = rel
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    let rel: Vec<&str> = rel.iter().map(String::as_str).collect();
    let doze = match rel.as_slice() {
        [] | [CERTS | "previous"] | [CERTS, UNDER] => {
            let is_link = std::fs::symlink_metadata(at).is_ok_and(|m| m.is_symlink());
            return if is_link { Whose::Doze } else { Whose::Folder };
        }
        [ROOT_CRT] => of_doze(at),
        // Doze's by the certificate beside it, whatever became of the key.
        [ROOT_KEY] => of_doze(&ca.join(ROOT_CRT)),
        [name] if at.is_file() => is_record(at, name),
        ["previous", name] => name
            .strip_suffix(".crt")
            .is_some_and(|fp| valid_fingerprint(fp) && (of_doze(at) || cert(at).is_none())),
        [CERTS, name] | [CERTS, UNDER, name] => is_leaf(at, name),
        _ => false,
    };
    if doze { Whose::Doze } else { Whose::Theirs }
}

/// The authority's own records, and a file of its that was half written when doze was stopped.
fn is_record(at: &Path, name: &str) -> bool {
    let text = || String::from_utf8_lossy(&std::fs::read(at).unwrap_or_default()).into_owned();
    let of_blocks = |text: &str| {
        crate::bundle::pem_blocks(text)
            .iter()
            .any(|pem| Certificate::from_pem(pem.as_bytes()).is_ok_and(|c| doze_made(&c)))
    };
    match name {
        ".lock" => std::fs::metadata(at).is_ok_and(|m| m.len() == 0),
        HISTORY => text()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .all(|l| l.contains(" pid=") && l.contains(" ppid=")),
        "previous.json" => serde_json::from_slice::<Vec<String>>(text().as_bytes())
            .is_ok_and(|all| all.iter().all(|fp| valid_fingerprint(fp))),
        "bundle.pem" => of_blocks(&text()),
        _ => ["root", "previous", "bundle"].contains(&half_written(name).unwrap_or_default()),
    }
}

/// A certificate that a doze authority issued, or the key beside one.
fn is_leaf(at: &Path, name: &str) -> bool {
    let issued = |crt: &Path| {
        cert(crt).is_some_and(|c| {
            let issuer = c.tbs_certificate().issuer().to_string();
            issuer.contains(&format!("CN={CA_COMMON_NAME}"))
        })
    };
    if !at.is_file() {
        false
    } else if name.ends_with(".key") {
        issued(&at.with_file_name(format!("{}.crt", name.trim_end_matches(".key"))))
    } else {
        issued(at) || half_written(name).is_some()
    }
}

/// What `name` was to become, without its ending: `<stem>.tmp.<pid>.<nanoseconds>` is written first and renamed.
#[must_use]
pub fn half_written(name: &str) -> Option<&str> {
    let (stem, rest) = name.rsplit_once(".tmp.")?;
    let (pid, nanos) = rest.split_once('.')?;
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (!stem.is_empty() && number(pid) && number(nanos)).then_some(stem)
}

fn cert(at: &Path) -> Option<Certificate> {
    Certificate::from_pem(std::fs::read(at).ok()?).ok()
}

fn of_doze(at: &Path) -> bool {
    cert(at).is_some_and(|c| doze_made(&c))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::ca::Ca;
    use doze_os::fs::sort;

    /// All that an authority writes is told to be doze's, and nothing that somebody put beside it.
    #[test]
    fn an_authority_is_told_file_by_file() {
        let home = crate::registry::tests::home();
        let ca = home.join("ca");
        Ca::load_or_create(&ca).unwrap();
        let now = Ca::rotate(&ca).unwrap();
        now.leaf("shop.doze").unwrap();
        std::fs::write(
            ca.join("bundle.pem"),
            std::fs::read(ca.join(ROOT_CRT)).unwrap(),
        )
        .unwrap();
        std::fs::write(ca.join("root.tmp.4711.1795311937000"), "half").unwrap();
        // Broken is still the authority's.
        std::fs::write(ca.join(ROOT_KEY), "garbage").unwrap();
        let of = |ca: &Path| sort(ca, &|at| whose(ca, at));
        let doze = of(&ca);
        assert!(doze.theirs.is_empty(), "{:?}", doze.theirs);
        let leaves = doze.doze.iter().filter(|p| p.starts_with(ca.join(CERTS)));
        assert!(leaves.count() >= 2, "{:?}", doze.doze);
        let theirs = [
            "my-company.key",
            "previous/letter.txt",
            "certs/bank.key",
            "certs/bank.crt",
            "certs/under/note",
            "root.key.bak",
        ];
        for name in theirs {
            std::fs::create_dir_all(ca.join(name).parent().unwrap()).unwrap();
            std::fs::write(ca.join(name), "mine").unwrap();
        }
        let mut stays = of(&ca).theirs;
        stays.sort();
        let mut want: Vec<_> = theirs.iter().map(|n| ca.join(n)).collect();
        want.sort();
        assert_eq!(stays, want);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
