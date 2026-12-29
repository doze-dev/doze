//! Projects that ran until a restart and that nothing brought back, for the login item did not run
//! (`doze_projects::at_login`): the app says it as it says any other reason, in its copy of the record alone.

use doze_os::after_restart::Item;
use doze_projects::{Project, after_restart::Ended, at_login};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How long the app says nothing of it: the login item starts at the same moment as an app that opens at login.
const ITS_TIME: Duration = Duration::from_secs(30);

/// Gives each of `records` of the doze home `home` that was missed the reason.
pub(super) fn look(home: &Path, records: &mut [Project]) {
    static FROM: OnceLock<Instant> = OnceLock::new();
    if FROM.get_or_init(Instant::now).elapsed() > ITS_TIME {
        mark(home, records, super::boot(), &login_items);
    }
}

fn mark(home: &Path, records: &mut [Project], boot: Option<&str>, there: &dyn Fn() -> Vec<Item>) {
    for p in records {
        let why = at_login::missed(home, p, (boot, Ended::Killed), there);
        if let Some(why) = why {
            p.left_down(boot.unwrap_or_default().to_owned(), &why);
        }
    }
}

/// The login items of this person that bring projects back.
fn login_items() -> Vec<Item> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let person = std::env::var_os("HOME").map(PathBuf::from);
    person
        .map(|p| doze_os::after_restart::there(&p, config.as_deref()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn a_project_that_nothing_looked_at_says_why() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("projects/shop");
        doze_projects::update(&dir, |p| {
            p.came_up(std::time::SystemTime::now().into(), Some("b-1".into()))
        })
        .unwrap();
        let after = |boot| {
            let mut all = doze_projects::list(home.path());
            mark(home.path(), &mut all, Some(boot), &Vec::new);
            all[0].not_back().map(str::to_owned)
        };
        assert_eq!(after("b-1"), None);
        assert!(after("b-2").unwrap().contains("login item"));
        // In its own copy alone.
        assert_eq!(doze_projects::load(&dir).unwrap().unwrap().not_back(), None);
    }
}
