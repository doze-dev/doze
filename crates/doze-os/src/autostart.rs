//! Opening the app at login, in the menu bar only (Go `internal/desk/autostart`): a LaunchAgent on macOS, an XDG
//! autostart entry on Linux. It writes and removes one file in the person's own folders, needs no privilege, and asks
//! launchd nothing: the agent runs at the next login. Windows has none yet.
//!
//! Every function takes the folder the file lives under, so a test (or a fixture run of the app) points it at a
//! temporary folder and never touches the person's real login items.

use std::io;
use std::path::{Path, PathBuf};

/// Names the login item on every platform.
pub const LABEL: &str = "dev.doze.app";

/// Where the login item lives under `user_home` (`config` is `$XDG_CONFIG_HOME`, used on Linux when set). `None` on a
/// platform with no login items doze knows how to write.
pub fn path_in(user_home: &Path, config: Option<&Path>) -> Option<PathBuf> {
    imp::path_in(user_home, config)
}

/// The login item is in place.
pub fn enabled(path: &Path) -> bool {
    path.is_file()
}

/// Puts the login item at `path`, starting `exe` with `args` (the menu bar only), or removes it.
pub fn set(path: &Path, on: bool, exe: &Path, args: &[&str]) -> io::Result<()> {
    if on {
        write(path, &imp::entry(&exe.to_string_lossy(), args))
    } else {
        remove(path)
    }
}

/// Writes a login item whole, or not at all.
pub(crate) fn write(path: &Path, text: &str) -> io::Result<()> {
    crate::guard::real_login_item(path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Takes a login item away; one that is not there is no failure.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    crate::guard::real_login_item(path);
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The path to write into a login item (Go `autostart.Stable`): the program itself inside an app bundle, else the
/// same program found on the `PATH` when it is the same file, so an upgrade into a new folder (Homebrew's Cellar) does
/// not leave the item pointing at a version that is gone.
pub fn stable(exe: &Path, path: Option<&std::ffi::OsStr>) -> PathBuf {
    if exe.to_string_lossy().contains(".app/Contents/MacOS/") {
        return exe.to_path_buf();
    }
    let Some(name) = exe.file_name() else {
        return exe.to_path_buf();
    };
    let on_path = path
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file());
    match on_path {
        Some(p) if std::fs::canonicalize(&p).ok() == std::fs::canonicalize(exe).ok() => {
            std::path::absolute(&p).unwrap_or(p)
        }
        _ => exe.to_path_buf(),
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // WHY: the macOS form; its test runs everywhere
/// A LaunchAgent named `label` that runs `exe` once at login, with the keys `more` beside the usual ones. It is not kept
/// alive: quitting the app from its menu means quit. Interactive, or launchd holds back what it starts, and what that
/// starts.
pub(crate) fn plist(label: &str, exe: &str, args: &[&str], more: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut argv = format!("    <string>{}</string>\n", esc(exe));
    for a in args {
        argv.push_str(&format!("    <string>{}</string>\n", esc(a)));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{argv}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Interactive</string>
{more}</dict>
</plist>
"#
    )
}

#[cfg_attr(target_os = "macos", allow(dead_code))] // WHY: the Linux form; its test runs everywhere
/// An XDG autostart entry, with what it is for in `comment`.
pub(crate) fn desktop(comment: &str, exe: &str, args: &[&str]) -> String {
    let quote = |s: &str| {
        let s = s.replace('%', "%%");
        if s.contains([' ', '\t', '"', '`', '$', '\\']) {
            format!(
                "\"{}\"",
                s.replace('\\', r"\\")
                    .replace('"', "\\\"")
                    .replace('`', "\\`")
                    .replace('$', "\\$")
            )
        } else {
            s
        }
    };
    let mut exec = quote(exe);
    for a in args {
        exec.push(' ');
        exec.push_str(&quote(a));
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=doze\nComment={comment}\nExec={exec}\nIcon=doze\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::{Path, PathBuf};

    pub(super) fn path_in(home: &Path, _config: Option<&Path>) -> Option<PathBuf> {
        Some(
            home.join("Library/LaunchAgents")
                .join(format!("{}.plist", super::LABEL)),
        )
    }

    pub(super) fn entry(exe: &str, args: &[&str]) -> String {
        super::plist(super::LABEL, exe, args, "")
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::path::{Path, PathBuf};

    pub(super) fn path_in(home: &Path, config: Option<&Path>) -> Option<PathBuf> {
        if cfg!(windows) {
            return None;
        }
        let dir = config.map_or_else(|| home.join(".config"), Path::to_path_buf);
        Some(
            dir.join("autostart")
                .join(format!("{}.desktop", super::LABEL)),
        )
    }

    pub(super) fn entry(exe: &str, args: &[&str]) -> String {
        super::desktop("doze in the menu bar", exe, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_is_written_and_removed_in_the_folder_given() {
        let home = tempfile::tempdir().unwrap();
        let Some(p) = path_in(home.path(), None) else {
            return;
        };
        assert!(p.starts_with(home.path()));
        assert!(!enabled(&p));
        set(
            &p,
            true,
            Path::new("/Applications/Doze.app/Contents/MacOS/doze-app"),
            &["--menu-bar"],
        )
        .unwrap();
        assert!(enabled(&p));
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("doze-app") && text.contains("--menu-bar"));
        set(&p, false, Path::new("x"), &[]).unwrap();
        assert!(!enabled(&p));
        set(&p, false, Path::new("x"), &[]).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_item_names_the_path_that_survives_an_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let cellar = dir.path().join("Cellar/1.0/bin");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&cellar).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let exe = cellar.join("doze-app");
        std::fs::write(&exe, "").unwrap();
        std::os::unix::fs::symlink(&exe, bin.join("doze-app")).unwrap();
        assert_eq!(stable(&exe, Some(bin.as_os_str())), bin.join("doze-app"));
        assert_eq!(stable(&exe, None), exe);
        let bundled = Path::new("/Applications/Doze.app/Contents/MacOS/doze-app");
        assert_eq!(stable(bundled, Some(bin.as_os_str())), bundled);
    }

    #[test]
    fn both_formats_quote_what_they_must() {
        let p = plist(LABEL, "/a & b/<doze>", &["--menu-bar"], "");
        assert!(p.contains("<string>/a &amp; b/&lt;doze&gt;</string>"));
        let d = desktop("doze", "/opt/my apps/doze $x", &["--menu-bar"]);
        assert!(d.contains("Exec=\"/opt/my apps/doze \\$x\" --menu-bar"));
    }
}
