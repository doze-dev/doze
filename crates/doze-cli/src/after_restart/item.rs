//! The login item that runs `doze __after-restart`, as this program puts it in place, renews it and takes it away. There is
//! one for the person, whichever doze put it there, the app's or a package's: whichever it runs does the same.
//!
//! | The item                       | At `doze up`, with the setting on                                 |
//! |--------------------------------|-------------------------------------------------------------------|
//! | is not there                   | is put there, and that is said, with how to turn it off           |
//! | runs one that is gone          | is put there anew, for this program (it was moved, or upgraded)   |
//! | runs a doze that nobody        | is put there anew, when this one is installed: a build, a         |
//! | installed                      | download or a preview had put it there                            |
//! | runs an older installed doze   | is put there anew, when this one is installed too                 |
//! | runs any other                 | stays as it is                                                    |
//!
//! Installed is what is where programs are put (`doze_os::after_restart::is_installed`), and older is what a login wrote down
//! of the version it ran. So trying another copy of doze changes nothing for the next login; `doze settings after-restart on`
//! has the item run the doze it is typed with, whichever that is. That the item did not run is no reason to write it: the
//! person may have switched it off in the system's settings.
//!
//! None is put there in CI, under a test, or for another doze home than the person's own: a `DOZE_HOME` that somebody sets
//! may be gone tomorrow, and a login does not know of it.

use crate::ctx::Ctx;
use crate::notice::Notices;
use doze_doctor::{Check, State};
use doze_os::after_restart::{Item, is_installed, place, there};
use doze_projects::{at_login, settings};
use std::io;
use std::path::{Path, PathBuf};

/// Where the item of this run goes, or why it has none, for a person.
pub(crate) fn wanted(ctx: &Ctx<'_>) -> Result<Item, &'static str> {
    if !is_own_home(ctx) {
        return Err("not for this doze home, which is not your own ~/.doze");
    }
    if in_ci(ctx) {
        return Err("not in CI");
    }
    if ctx.host.boot_id().is_none() {
        return Err("not on this system yet");
    }
    let Some(at) = ctx.host.login_items() else {
        return Err("not here");
    };
    place(&at.home, at.config.as_deref(), at.session)
        .ok_or("this system has neither systemd for each user nor a desktop that starts programs at a login")
}

fn in_ci(ctx: &Ctx<'_>) -> bool {
    ctx.var("CI").is_some_and(|v| v != "false")
}

fn is_own_home(ctx: &Ctx<'_>) -> bool {
    let real = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
    let own = ctx.host.person_home();
    own.is_some_and(|own| real(&own) == real(&ctx.home))
}

/// The items that are there. None for another doze home than the person's own: they are not that one's.
pub(crate) fn all(ctx: &Ctx<'_>) -> Vec<Item> {
    let at = ctx.host.login_items().filter(|_| is_own_home(ctx));
    at.map(|at| there(&at.home, at.config.as_deref()))
        .unwrap_or_default()
}

/// This doze, as an item runs it.
fn own(ctx: &Ctx<'_>) -> io::Result<PathBuf> {
    let exe = ctx.host.exe().ok_or(io::ErrorKind::NotFound)?;
    let path = ctx.var("PATH").map(std::ffi::OsString::from);
    Ok(doze_os::autostart::stable(&exe, path.as_deref()))
}

/// Whether the item that runs `other`, which is there, is to run `own` from now on: the table above. `at_login` is what the
/// last login wrote down.
fn takes_over(
    (own, version): (&Path, &str),
    other: &Path,
    at_login: &at_login::AtLogin,
    person: &Path,
) -> bool {
    if own == other || !is_installed(own, person) {
        return false;
    }
    let older = || {
        // By the file: the item may name a link to it.
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let known = real(Path::new(&at_login.program)) == real(other);
        known && doze_module_proto::version::older(&at_login.version, version)
    };
    !is_installed(other, person) || older()
}

/// Puts `item` there for this program, and takes away one of another form that is left.
pub(crate) fn put(ctx: &Ctx<'_>, item: &Item) -> io::Result<()> {
    item.put(&own(ctx)?)?;
    for old in all(ctx).iter().filter(|old| *old != item) {
        old.remove()?;
    }
    Ok(())
}

/// For `doze doctor`: that nothing brings the projects back here although the setting is on.
pub(crate) fn check(ctx: &Ctx<'_>) -> Option<Check> {
    ctx.host.login_items().filter(|_| is_own_home(ctx))?;
    let any = || !doze_projects::list(&ctx.home).is_empty();
    if in_ci(ctx) || !settings::after_restart(&ctx.home) || !any() {
        return None;
    }
    let said = match wanted(ctx) {
        Err(why) => format!("projects do not come back by themselves: {why}"),
        Ok(item) if item.program().is_some_and(|p| p.is_file()) => return None,
        Ok(_) => "projects do not come back by themselves: the login item is not there · doze settings after-restart on".into(),
    };
    Some(Check::new("after a restart", State::Warn, said))
}

/// After a `doze up`: the table above. What cannot be written is said and no failure of the `up`.
/// `dir`: the state folder of the project that is up.
pub(crate) fn at_up(ctx: &Ctx<'_>, dir: &Path, notices: &mut Notices) {
    if !settings::after_restart(&ctx.home) {
        return;
    }
    let Ok(item) = wanted(ctx) else {
        return;
    };
    if !doze_projects::is_among(&ctx.home, dir) {
        notices.add(format!(
            "this project does not come back by itself after a restart: its state is in {}, and doze starts nothing on a folder of your own while nobody is there",
            dir.display()
        ));
        return;
    }
    let runs = item.program().filter(|_| item.is_there());
    let person = ctx.host.login_items().map(|at| at.home).unwrap_or_default();
    let stays = |other: &PathBuf| {
        let own = own(ctx).unwrap_or_default();
        let this = (own.as_path(), crate::ctx::VERSION);
        other.is_file() && !takes_over(this, other, &at_login::load(&ctx.home), &person)
    };
    if runs.as_ref().is_some_and(stays) {
        return;
    }
    match put(ctx, &item) {
        Ok(()) if runs.is_some() => {}
        Ok(()) => notices.add(
            "your projects come back by themselves after a restart, asleep; `doze settings after-restart off` turns that off",
        ),
        Err(e) => notices.add(format!(
            "your projects will not come back by themselves after a restart: {}: {e}",
            item.file().display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_installed_doze_takes_the_item_and_never_from_a_newer_one() {
        let (app, brew) = (
            "/Applications/Doze.app/Contents/MacOS/doze-app",
            "/opt/homebrew/bin/doze",
        );
        let build = "/Users/me/code/doze/target/debug/doze";
        let ran = |program: &str, version: &str| at_login::AtLogin {
            program: program.into(),
            version: version.into(),
            ..at_login::AtLogin::default()
        };
        let unknown = at_login::AtLogin::default();
        for (own, version, other, last, takes) in [
            (app, "0.5.0", build, &unknown, true),
            (build, "0.5.0", app, &ran(app, "0.4.0"), false),
            (app, "0.5.0", brew, &unknown, false),
            (app, "0.5.0", brew, &ran(brew, "0.4.9"), true),
            (app, "0.5.0", brew, &ran(brew, "0.10.0"), false),
            (app, "0.5.0", brew, &ran(brew, "0.5.0"), false),
            (app, "0.5.0-beta.2", brew, &ran(brew, "0.5.0-beta.1"), true),
            (app, "0.5.0-beta.2", brew, &ran(brew, "0.4.9"), true),
            (app, "0.5.0", brew, &ran(brew, "0.5.0-beta.2"), true),
            (app, "0.5.0-beta.1", brew, &ran(brew, "0.5.0-beta.2"), false),
            (app, "0.5.0-beta.2", brew, &ran(brew, "0.5.0"), false),
            (
                app,
                "0.5.0",
                brew,
                &ran("/usr/local/bin/doze", "0.4.0"),
                false,
            ),
            (app, "dev", brew, &ran(brew, "0.4.0"), false),
            (app, "0.5.0", app, &ran(app, "0.4.0"), false),
        ] {
            let took = takes_over(
                (Path::new(own), version),
                Path::new(other),
                last,
                Path::new("/Users/me"),
            );
            assert_eq!(took, takes, "{own} {version} from {other}");
        }
    }
}
