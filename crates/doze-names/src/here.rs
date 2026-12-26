//! Whether an app on this machine that looks a `.doze` name up is answered from a home's registry: what decides, before a
//! stack starts, if its services are told each other's names or 127.0.0.1 and a port. Only what stands on the machine is
//! looked at (the route, and whose registry the network daemon's job serves), for no name has been claimed yet;
//! [`crate::settle::system_leads_here`] asks for one that has.

use crate::setup::Paths;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an answer counts: on Linux it takes another program, and one command asks more than once.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

static LOOKED: Mutex<Option<(PathBuf, Instant, bool)>> = Mutex::new(None);

/// Whether this machine leads the names in the registry of `home` to it. Never of a test's home: the machine is not
/// asked.
pub fn names_lead_here(home: &Path) -> bool {
    if doze_os::guard::kept_from_the_machine() {
        return false;
    }
    let mut looked = LOOKED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((of, at, leads)) = looked.as_ref()
        && of == home
        && at.elapsed() < LOOK_AGAIN
    {
        return *leads;
    }
    let leads = crate::trust_store::domain_routed(crate::SUFFIX).0
        && !serves_another_home(&Paths::system(), home);
    *looked = Some((home.to_path_buf(), Instant::now(), leads));
    leads
}

/// Whether the network daemon's job on this machine is for another home's registry. Without a job that can be read it is
/// not said to be: whichever doze program holds the resolver then answers, from its own home.
fn serves_another_home(paths: &Paths, home: &Path) -> bool {
    let job = match crate::setup::Os::native() {
        crate::setup::Os::Mac => &paths.launchd_job,
        crate::setup::Os::Linux => &paths.netd_unit,
        _ => return false,
    };
    std::fs::read_to_string(job).is_ok_and(|text| names_another(&text, home))
}

/// Whether `job`'s text names a registry, and not that of `home`.
fn names_another(job: &str, home: &Path) -> bool {
    let text = job.replace("&amp;", "&");
    let mine = home.join(crate::registry::FILE_NAME);
    if text.contains(&*mine.to_string_lossy()) {
        return false;
    }
    let mut words = text.split(['<', '>', '"', '\n', ' ']);
    let Some(served) = words.find(|w| Path::new(w).ends_with(crate::registry::FILE_NAME)) else {
        return false;
    };
    // The same folder by another spelling is the same home.
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let theirs = Path::new(served).parent().and_then(real);
    theirs.is_none() || theirs != real(home)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The jobs are launchd's and systemd's, with paths as those systems write them.
    #[cfg(unix)]
    #[test]
    fn a_job_for_another_homes_registry_does_not_lead_here() {
        let file = crate::registry::FILE_NAME;
        let mac = |home: &str| {
            format!("<array>\n<string>--netd</string>\n<string>{home}/{file}</string>\n</array>")
        };
        let linux = |home: &str| {
            format!("[Service]\nExecStart=/usr/local/libexec/doze-netd --netd {home}/{file}\n")
        };
        let home = Path::new("/Users/me/.doze");
        for text in [mac("/Users/me/.doze"), linux("/Users/me/.doze")] {
            assert!(!names_another(&text, home), "{text}");
        }
        for text in [mac("/Users/you/.doze"), linux("/tmp/other")] {
            assert!(names_another(&text, home), "{text}");
        }
        assert!(!names_another("nothing about a registry", home));
        // A folder with an ampersand or a space in its name, as launchd's file writes it.
        let odd = mac("/Users/a &amp; b/.doze");
        assert!(!names_another(&odd, Path::new("/Users/a & b/.doze")));
    }

    #[test]
    fn a_tests_home_is_never_led_to() {
        assert!(!names_lead_here(Path::new("/nonexistent")));
    }
}
