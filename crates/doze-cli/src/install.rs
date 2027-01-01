//! How this doze was installed, read from where its program is, so "update" can name the exact command
//! ("the exact command for how they installed doze").

use std::path::Path;

/// The ways doze arrives on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Homebrew's `doze`: `brew upgrade doze`.
    Brew,
    /// Homebrew's `doze-beta`: `brew upgrade doze-beta` brings the next beta, and then the final release.
    BrewBeta,
    /// Doze.app (the download or the cask): the app updates itself.
    App,
    /// Anything else: a release archive unpacked by hand, a build from source.
    Manual,
}

/// What the betas are called in Homebrew, the formula and the cask.
const BETA: &str = "doze-beta";

/// Where doze's releases are published: the Rust doze goes to doze-dev/doze, as Go's did
/// (`.github/workflows/release.yml`). The app's About links each release's page under [`RELEASES`] in the same
/// repository.
pub const REPO: &str = "doze-dev/doze";

/// The releases page, for an install doze cannot update itself.
pub const RELEASES: &str = "https://github.com/doze-dev/doze/releases";

impl Install {
    /// Reads the install from the program's path.
    pub fn of(exe: Option<&Path>) -> Install {
        let path = exe
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if path.contains(".app/Contents/") {
            Install::App
        } else if ["/Cellar/", "/homebrew/", "/linuxbrew/"]
            .iter()
            .any(|m| path.contains(m))
        {
            match exe.is_some_and(from_beta) {
                true => Install::BrewBeta,
                false => Install::Brew,
            }
        } else {
            Install::Manual
        }
    }

    /// How to update, in a few words a person can act on.
    pub fn how(self) -> &'static str {
        match self {
            Install::Brew => "brew upgrade doze",
            Install::BrewBeta => "brew upgrade doze-beta",
            Install::App => "in the app: Settings › About",
            Install::Manual => RELEASES,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Install::Brew | Install::BrewBeta => "Homebrew",
            Install::App => "the app",
            Install::Manual => "a download",
        }
    }

    /// What Homebrew calls this doze, if it came from there.
    pub fn package(self) -> Option<&'static str> {
        match self {
            Install::Brew => Some("doze"),
            Install::BrewBeta => Some(BETA),
            Install::App | Install::Manual => None,
        }
    }
}

/// Whether a `doze` in Homebrew's folders is `doze-beta`'s: where the link on the PATH leads is the formula's folder, or
/// the app that the cask of that name put in place.
fn from_beta(exe: &Path) -> bool {
    let real = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let real = real.to_string_lossy().replace('\\', "/");
    if real.contains(".app/Contents/") {
        let prefix = exe.parent().and_then(Path::parent);
        return prefix.is_some_and(|p| p.join("Caskroom").join(BETA).exists());
    }
    real.contains(&format!("/Cellar/{BETA}/"))
}

/// What Homebrew calls the app of doze `version`, for the command that updates it. The app cannot see from its own place
/// which cask brought it. `doze-beta` stays that also when it has brought a final release, so the cask's own folder under
/// one of `prefixes` (where Homebrew is) is asked too.
pub fn app_package(version: &str, prefixes: &[&Path]) -> &'static str {
    let there = |p: &&Path| p.join("Caskroom").join(BETA).exists();
    if doze_module_proto::version::beta(version) || prefixes.iter().any(there) {
        BETA
    } else {
        "doze"
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::app_package;
    use super::{Install, RELEASES, REPO};
    use std::path::Path;

    #[test]
    fn homebrews_two_names_are_told_apart() {
        for (at, how) in [
            (
                "/opt/homebrew/Cellar/doze/0.4.0/bin/doze",
                "brew upgrade doze",
            ),
            (
                "/opt/homebrew/Cellar/doze-beta/0.4.0/bin/doze",
                "brew upgrade doze-beta",
            ),
            (
                "/home/linuxbrew/.linuxbrew/Cellar/doze-beta/0.4.0-beta.1/bin/doze",
                "brew upgrade doze-beta",
            ),
            (
                "/Applications/Doze.app/Contents/MacOS/doze",
                "in the app: Settings › About",
            ),
        ] {
            assert_eq!(Install::of(Some(Path::new(at))).how(), how, "{at}");
        }
    }

    #[cfg(unix)]
    #[test]
    #[allow(clippy::unwrap_used)] // WHY: a test
    fn a_link_in_homebrews_bin_says_which_it_is_by_where_it_leads() {
        let dir = std::env::temp_dir().join(format!("doze-brew-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let brew = dir.join("homebrew");
        let link = brew.join("bin/doze");
        let lead_to = |to: &Path| {
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::create_dir_all(brew.join("bin")).unwrap();
            std::fs::write(to, "").unwrap();
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(to, &link).unwrap();
            Install::of(Some(&link))
        };
        assert_eq!(lead_to(&brew.join("Cellar/doze/1/bin/doze")), Install::Brew);
        assert_eq!(
            lead_to(&brew.join("Cellar/doze-beta/1/bin/doze")),
            Install::BrewBeta
        );
        // The cask's link leads to the app, and only the cask's folder says which cask it was.
        let app = dir.join("Doze.app/Contents/MacOS/doze");
        assert_eq!(lead_to(&app), Install::Brew);
        assert_eq!(app_package("0.4.0", &[&brew]), "doze");
        std::fs::create_dir_all(brew.join("Caskroom/doze-beta")).unwrap();
        assert_eq!(lead_to(&app), Install::BrewBeta);
        assert_eq!(app_package("0.4.0", &[&brew]), "doze-beta");
        assert_eq!(app_package("0.4.0-beta.1", &[]), "doze-beta");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_releases_page_is_the_repository_the_release_workflow_publishes_to() {
        assert_eq!(RELEASES, format!("https://github.com/{REPO}/releases"));
        let workflow = include_str!("../../../.github/workflows/release.yml");
        assert!(
            workflow.contains(&format!("-R {REPO} ")),
            "release.yml publishes to {REPO}"
        );
    }
}
