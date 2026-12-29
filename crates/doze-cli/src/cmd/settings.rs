//! `doze settings`: what a person sets for doze on this computer, for every project at once. Whatever is a project's own
//! is in its doze.hcl. The app's Settings run these same commands.

use crate::after_restart::{from_now_on, item};
use crate::cli::setup::Settings;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::notice::Notices;
use crate::output::{Done, Outcome};
use crate::paint::Paint;
use crate::view::View;
use doze_projects::settings;
use serde::Serialize;

/// The settings by the words they are typed with, in the order they are listed.
pub(crate) const NAMES: [&str; 1] = ["after-restart"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    /// Projects that ran come back after a restart of the computer, asleep.
    after_restart: bool,
    /// What starts them at a login; empty when nothing does.
    login_item: String,
    /// Why nothing does although it is on; empty otherwise.
    #[serde(skip_serializing_if = "str::is_empty")]
    not_here: &'static str,
    /// What is wrong with it, for a person; empty otherwise.
    #[serde(skip_serializing_if = "String::is_empty")]
    problem: String,
}

impl Listing {
    fn of(ctx: &Ctx<'_>) -> Listing {
        let there = item::all(ctx).into_iter().next();
        let on = settings::after_restart(&ctx.home);
        Listing {
            after_restart: on,
            login_item: there
                .map(|i| i.file().display().to_string())
                .unwrap_or_default(),
            not_here: item::wanted(ctx).err().filter(|_| on).unwrap_or_default(),
            problem: problem(ctx, on).unwrap_or_default(),
        }
    }

    pub(crate) fn human(&self, p: Paint) -> String {
        let (word, what) = if self.after_restart {
            (
                "on",
                "projects that ran come back after a restart, all asleep",
            )
        } else {
            (
                "off",
                "after a restart nothing runs until `doze up`, in each project",
            )
        };
        let mut out = format!("after-restart  {}\n", p.bold(word));
        out.push_str(&format!("  {what}\n"));
        if !self.not_here.is_empty() {
            out.push_str(&format!("  it does not work here: {}\n", self.not_here));
        } else if self.after_restart && self.login_item.is_empty() {
            out.push_str("  the next `doze up` puts the login item in place that does it\n");
        } else if !self.login_item.is_empty() {
            out.push_str(&format!("  by the login item {}\n", self.login_item));
        }
        if !self.problem.is_empty() {
            out.push_str(&format!("  {}\n", p.warn(&self.problem)));
        }
        out
    }
}

/// What a person would not see otherwise: the settings cannot be read, or the item does not do its work.
fn problem(ctx: &Ctx<'_>, on: bool) -> Option<String> {
    if !on {
        return settings::broken(&ctx.home);
    }
    let there = item::all(ctx);
    let runs = there.first()?.program();
    if !runs.is_some_and(|p| p.is_file()) {
        return Some(doze_os::after_restart::did_not_run(&there));
    }
    let all = doze_projects::list(&ctx.home);
    let why = all
        .iter()
        .find_map(|p| crate::after_restart::missed(ctx, p));
    why.map(|why| format!("at the last login {why}"))
}

pub(crate) fn run(ctx: &Ctx<'_>, a: &Settings, notices: &mut Notices) -> Outcome {
    if let Some(name) = a.name.as_deref().filter(|n| !NAMES.contains(n)) {
        return Err(
            Diagnostic::new(ids::USAGE, format!("there is no setting {name:?}"))
                .fix(format!("doze settings lists them: {}", NAMES.join(", "))),
        );
    }
    match a.value.as_deref() {
        None => {}
        Some("on") => turn(ctx, true, notices)?,
        Some("off") => turn(ctx, false, notices)?,
        Some(other) => {
            return Err(Diagnostic::new(
                ids::USAGE,
                format!("after-restart is on or off, not {other:?}"),
            )
            .fix("doze settings after-restart on"));
        }
    }
    Ok(Done::ok(View::Settings(Listing::of(ctx))))
}

/// The setting first: with it off the item does nothing, wherever it is.
fn turn(ctx: &Ctx<'_>, on: bool, notices: &mut Notices) -> Result<(), Diagnostic> {
    if on && !settings::after_restart(&ctx.home) {
        from_now_on(&ctx.home);
    }
    settings::set_after_restart(&ctx.home, on).map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("could not save the setting: {e}"),
        )
    })?;
    if !on {
        for old in item::all(ctx) {
            if let Err(e) = old.remove() {
                notices.add(format!(
                    "{} is still there, and does nothing while this is off: {e}",
                    old.file().display()
                ));
            }
        }
        return Ok(());
    }
    let Ok(item) = item::wanted(ctx) else {
        return Ok(());
    };
    item::put(ctx, &item).map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!(
                "could not write the login item {}: {e}",
                item.file().display()
            ),
        )
    })
}
