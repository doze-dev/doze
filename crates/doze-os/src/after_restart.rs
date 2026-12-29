//! The login item that brings projects back after the computer restarted: at the person's next login the system runs one
//! hidden command of doze ([`ARG`]), which does its work and ends. It is another item than the app's own "Open at login"
//! ([`crate::autostart`]): each is there or not whatever the other is.
//!
//! | The system                                    | What it is                                                  |
//! |-----------------------------------------------|-------------------------------------------------------------|
//! | macOS                                         | a LaunchAgent, `~/Library/LaunchAgents`                     |
//! | Linux with systemd for each user              | a user unit, `~/.config/systemd/user`, wanted at each login |
//! | Linux without it, with a desktop              | an XDG autostart entry, `~/.config/autostart`               |
//! | Linux with neither, Windows                   | none: doze says so                                          |
//!
//! It is files in the person's own folders and nothing else: neither launchd nor systemd is asked anything, for both read
//! them at the next login. Every function takes the folder they are under, so a test never comes near the person's.

use crate::autostart::{desktop, plist, remove, write};
use std::io;
use std::path::{Path, PathBuf};

/// Names the item on every platform.
pub const LABEL: &str = "dev.doze.after-restart";

/// The hidden command it runs.
pub const ARG: &str = "__after-restart";

const WHAT: &str = "Brings doze's projects back after a restart, asleep";

/// Which programs run what a person has set to start at their login, on Linux.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Session {
    /// systemd, with a manager for this user.
    pub systemd: bool,
    /// A desktop that knows XDG autostart.
    pub desktop: bool,
}

impl Session {
    /// The one this process runs in; `var` reads its environment.
    pub fn now(var: impl Fn(&str) -> Option<String>) -> Session {
        let runtime = var("XDG_RUNTIME_DIR").map(PathBuf::from);
        Session {
            systemd: Path::new("/run/systemd/system").is_dir()
                && runtime.is_some_and(|d| d.join("systemd").is_dir()),
            desktop: var("XDG_CURRENT_DESKTOP").is_some(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Agent,
    Unit,
    Entry,
}

/// The item, at its place, there or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    kind: Kind,
    file: PathBuf,
    /// What makes systemd start the unit at each login: a link to it.
    wanted: Option<PathBuf>,
}

/// Every form this system may have the item in, the one to use first; `config` is `$XDG_CONFIG_HOME`.
fn forms(home: &Path, config: Option<&Path>) -> Vec<Item> {
    if cfg!(windows) {
        return Vec::new();
    }
    if cfg!(target_os = "macos") {
        return vec![Item {
            kind: Kind::Agent,
            file: home
                .join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist")),
            wanted: None,
        }];
    }
    let config = config.map_or_else(|| home.join(".config"), Path::to_path_buf);
    let units = config.join("systemd/user");
    let unit = format!("{LABEL}.service");
    vec![
        Item {
            kind: Kind::Unit,
            wanted: Some(units.join("default.target.wants").join(&unit)),
            file: units.join(unit),
        },
        Item {
            kind: Kind::Entry,
            file: config.join("autostart").join(format!("{LABEL}.desktop")),
            wanted: None,
        },
    ]
}

/// Where the item goes for the person whose folder is `home`. `None`: nothing here starts anything at a login that doze
/// knows of.
pub fn place(home: &Path, config: Option<&Path>, session: Session) -> Option<Item> {
    forms(home, config).into_iter().find(|i| match i.kind {
        Kind::Agent => true,
        Kind::Unit => session.systemd,
        Kind::Entry => session.desktop,
    })
}

/// The items that are there, in whatever form: the session may have been another one when it was put there.
pub fn there(home: &Path, config: Option<&Path>) -> Vec<Item> {
    let mut all = forms(home, config);
    all.retain(Item::is_there);
    all
}

impl Item {
    /// The file that is the item.
    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn is_there(&self) -> bool {
        self.file.is_file() && self.wanted.as_ref().is_none_or(|w| w.is_symlink())
    }

    /// The program it runs, when it is there and says one.
    pub fn program(&self) -> Option<PathBuf> {
        let text = std::fs::read_to_string(&self.file).ok()?;
        let said = match self.kind {
            Kind::Agent => {
                let (_, args) = text.split_once("<array>")?;
                let (_, first) = args.split_once("<string>")?;
                let (first, _) = first.split_once("</string>")?;
                first
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&")
            }
            Kind::Unit => first_word(text.lines().find_map(|l| l.strip_prefix("ExecStart="))?),
            Kind::Entry => first_word(text.lines().find_map(|l| l.strip_prefix("Exec="))?),
        };
        (!said.is_empty()).then(|| PathBuf::from(said))
    }

    /// Puts it in its place, running `exe`.
    pub fn put(&self, exe: &Path) -> io::Result<()> {
        let exe = exe.to_string_lossy();
        let text = match self.kind {
            // What it starts goes on when it ends.
            Kind::Agent => plist(
                LABEL,
                &exe,
                &[ARG],
                "  <key>AbandonProcessGroup</key>\n  <true/>\n",
            ),
            Kind::Unit => unit(&exe),
            Kind::Entry => desktop(WHAT, &exe, &[ARG]),
        };
        write(&self.file, &text)?;
        match &self.wanted {
            Some(link) => wanted(link, &self.file),
            None => Ok(()),
        }
    }

    /// Takes it away; one that is not there is no failure.
    pub fn remove(&self) -> io::Result<()> {
        if let Some(link) = &self.wanted {
            remove(link)?;
        }
        remove(&self.file)
    }
}

/// The link at `link` that has systemd start the unit `file` when the person logs in.
fn wanted(link: &Path, file: &Path) -> io::Result<()> {
    if std::fs::read_link(link).is_ok_and(|to| to == file) {
        return Ok(());
    }
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir)?;
    }
    remove(link)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(file, link)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// A systemd user unit that runs `exe` once at login. The projects' daemons are of its group from then on, so it stays
/// "active" with no process of its own: systemd kills what is left of a unit that has ended. When the last session ends it
/// asks them all to stop, as any login's programs are asked, and gives them the time a database needs.
fn unit(exe: &str) -> String {
    let exe = exe
        .replace('\\', r"\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!(
        "[Unit]\nDescription={WHAT}\n\n[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart=\"{exe}\" {ARG}\n\
         KillMode=control-group\nTimeoutStopSec=110\n\n[Install]\nWantedBy=default.target\n"
    )
}

/// The first word of a command line as this module and [`desktop`] write one.
fn first_word(line: &str) -> String {
    let (quoted, rest) = match line.strip_prefix('"') {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => break,
            ' ' if !quoted => break,
            '\\' if quoted => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out.replace("%%", "%")
}

/// Whether `exe` is a doze that a person installed, by where it is: the app among the applications, or a program where
/// packages and people put them. A build, a download, a copy on another disk or a preview is none.
pub fn is_installed(exe: &Path, person: &Path) -> bool {
    const SYSTEM: [&str; 6] = [
        "/Applications",
        "/opt/homebrew",
        "/usr/local",
        "/usr/bin",
        "/home/linuxbrew",
        "/nix/store",
    ];
    const OWN: [&str; 3] = ["Applications", ".local/bin", "bin"];
    SYSTEM.iter().any(|d| exe.starts_with(d)) || OWN.iter().any(|d| exe.starts_with(person.join(d)))
}

/// Why nothing ran at the last login, as far as the items that are `there` tell, and what to do about it. The system says
/// nothing of an item it was told to leave out, so where that is switched is named.
pub fn did_not_run(there: &[Item]) -> String {
    let Some(item) = there.first() else {
        return "doze's login item is not there · doze settings after-restart on puts it there"
            .into();
    };
    let Some(runs) = item.program() else {
        return format!(
            "doze's login item {} cannot be read · doze settings after-restart on writes it anew",
            item.file.display()
        );
    };
    let there = runs.is_file();
    let runs = runs.display();
    if !there {
        return format!("doze's login item runs {runs}, which is gone · doze up puts that right");
    }
    let look = match item.kind {
        Kind::Agent => {
            "allow doze in System Settings, General, Login Items & Extensions".to_owned()
        }
        Kind::Unit => format!("systemctl --user status {LABEL} says why"),
        Kind::Entry => "look whether your desktop's settings start doze at login".to_owned(),
    };
    format!(
        "doze's login item did not run · {look}. It runs {runs}; doze settings after-restart on has it run the doze you type that with"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    const ODD: &str = "/opt/my \"apps\" & 100%/<doze>\\x";

    /// Each form is put, read, renewed and taken away in the folder that is given, on whatever system this runs.
    #[cfg(unix)]
    #[test]
    fn every_form_is_written_read_and_removed_in_the_folder_given() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".config");
        let units = config.join("systemd/user");
        let item = |kind, file: PathBuf, wanted| Item { kind, file, wanted };
        let link = units.join("default.target.wants/x.service");
        for item in [
            item(Kind::Agent, home.path().join("agents/x.plist"), None),
            item(Kind::Unit, units.join("x.service"), Some(link.clone())),
            item(Kind::Entry, config.join("autostart/x.desktop"), None),
        ] {
            assert!(!item.is_there() && item.program().is_none());
            for exe in [ODD, "/usr/local/bin/doze"] {
                item.put(Path::new(exe)).unwrap();
                assert!(item.is_there(), "{item:?}");
                assert_eq!(item.program().as_deref(), Some(Path::new(exe)), "{item:?}");
                let text = std::fs::read_to_string(item.file()).unwrap();
                assert!(text.contains(ARG), "{text}");
            }
            item.remove().unwrap();
            assert!(!item.file().exists() && !item.is_there());
            item.remove().unwrap();
        }
        assert!(!link.is_symlink());
    }

    #[test]
    fn it_goes_where_the_system_looks_at_a_login() {
        let at = |systemd, desktop| {
            place(Path::new("/h"), None, Session { systemd, desktop })
                .map(|i| i.file().to_string_lossy().into_owned())
        };
        if cfg!(windows) {
            assert_eq!(at(true, true), None);
        } else if cfg!(target_os = "macos") {
            let agent = "/h/Library/LaunchAgents/dev.doze.after-restart.plist";
            assert_eq!(at(false, false).as_deref(), Some(agent));
        } else {
            let unit = "/h/.config/systemd/user/dev.doze.after-restart.service";
            let entry = "/h/.config/autostart/dev.doze.after-restart.desktop";
            assert_eq!(at(true, true).as_deref(), Some(unit));
            assert_eq!(at(false, true).as_deref(), Some(entry));
            assert_eq!(at(false, false), None);
        }
    }

    #[test]
    fn a_build_or_a_download_is_no_installed_doze() {
        for (exe, is) in [
            ("/Applications/Doze.app/Contents/MacOS/doze-app", true),
            (
                "/Users/me/Applications/Doze.app/Contents/MacOS/doze-app",
                true,
            ),
            ("/opt/homebrew/bin/doze", true),
            ("/Users/me/.local/bin/doze", true),
            ("/usr/bin/doze", true),
            ("/Users/me/code/doze/target/debug/doze", false),
            (
                "/Users/me/Downloads/Doze.app/Contents/MacOS/doze-app",
                false,
            ),
            ("/Volumes/Doze/Doze.app/Contents/MacOS/doze-app", false),
            ("/Users/you/.local/bin/doze", false),
        ] {
            assert_eq!(
                is_installed(Path::new(exe), Path::new("/Users/me")),
                is,
                "{exe}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_item_that_did_not_run_says_where_to_look() {
        let home = tempfile::tempdir().unwrap();
        assert!(did_not_run(&[]).contains("is not there"));
        for (kind, look) in [
            (Kind::Agent, "System Settings, General, Login Items"),
            (Kind::Unit, "systemctl --user status dev.doze.after-restart"),
            (Kind::Entry, "desktop"),
        ] {
            let item = Item {
                kind,
                file: home.path().join("x"),
                wanted: None,
            };
            item.put(Path::new("/bin/sh")).unwrap();
            let said = did_not_run(std::slice::from_ref(&item));
            assert!(said.contains(look) && said.contains("/bin/sh"), "{said}");
            item.put(Path::new("/nowhere/doze")).unwrap();
            let said = did_not_run(std::slice::from_ref(&item));
            assert!(said.contains("/nowhere/doze, which is gone"), "{said}");
            item.remove().unwrap();
        }
    }

    /// It is not the app's item: neither switch turns the other.
    #[test]
    fn it_is_beside_the_apps_own_item() {
        let home = tempfile::tempdir().unwrap();
        let session = Session {
            systemd: false,
            desktop: true,
        };
        let Some(item) = place(home.path(), None, session) else {
            return;
        };
        let app = crate::autostart::path_in(home.path(), None).unwrap();
        let set = |on| {
            crate::autostart::set(&app, on, Path::new("/a/doze-app"), &["--menu-bar"]).unwrap()
        };
        item.put(Path::new("/a/doze")).unwrap();
        assert!(!crate::autostart::enabled(&app));
        set(true);
        item.remove().unwrap();
        assert!(crate::autostart::enabled(&app));
        item.put(Path::new("/a/doze")).unwrap();
        set(false);
        assert_eq!(there(home.path(), None), [item]);
    }

    /// Whatever a test does, the person's own login items are neither written nor removed. One that is told that it may is
    /// not asked to try.
    #[test]
    fn a_test_cannot_touch_the_persons_login_items() {
        if !crate::guard::kept_from_the_machine() {
            return;
        }
        let ids = crate::privilege::ids();
        let Some(home) = ids.and_then(|(uid, _)| crate::privilege::home_of(uid)) else {
            return;
        };
        for item in forms(&home, None) {
            let put = std::panic::catch_unwind(|| item.put(Path::new("/x/doze")));
            assert!(put.is_err(), "{item:?}");
            // Never the item itself: where the guard is missing this would take it away.
            let near = Item {
                file: item.file.with_extension("no-such-item"),
                wanted: None,
                ..item
            };
            let removed = std::panic::catch_unwind(|| near.remove());
            assert!(removed.is_err(), "{near:?}");
        }
    }
}
