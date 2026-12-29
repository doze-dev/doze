//! The login item that runs `doze __after-restart`, as this program puts it in place, renews it and takes it away. There is
//! one for the person, whichever doze put it there, the app's or a package's: whichever it runs does the same.
//!
//! | The item                       | At `doze up`, with the setting on                                 |
//! |--------------------------------|-------------------------------------------------------------------|
//! | is not there                   | is put there, and that is said, with how to turn it off           |
//! | runs a program that is there   | stays as it is                                                    |
//! | runs one that is gone          | is put there anew, for this program (it was moved, or upgraded)   |
//!
//! None is put there in CI, under a test, or for another doze home than the person's own: a `DOZE_HOME` that somebody sets
//! may be gone tomorrow, and a login does not know of it.

use crate::ctx::Ctx;
use crate::notice::Notices;
use doze_doctor::{Check, State};
use doze_os::after_restart::{Item, place, there};
use doze_projects::settings;
use std::io;
use std::path::PathBuf;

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

/// Puts `item` there for this program, and takes away one of another form that is left.
pub(crate) fn put(ctx: &Ctx<'_>, item: &Item) -> io::Result<()> {
    let exe = ctx.host.exe().ok_or(io::ErrorKind::NotFound)?;
    let path = ctx.var("PATH").map(std::ffi::OsString::from);
    item.put(&doze_os::autostart::stable(&exe, path.as_deref()))?;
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
pub(crate) fn at_up(ctx: &Ctx<'_>, notices: &mut Notices) {
    if !settings::after_restart(&ctx.home) {
        return;
    }
    let Ok(item) = wanted(ctx) else {
        return;
    };
    let runs = item.program().filter(|_| item.is_there());
    if runs.as_ref().is_some_and(|p| p.is_file()) {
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
