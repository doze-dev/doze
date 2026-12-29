//! Whether a project that ran before a restart may start again with nobody there, and why not:
//!
//! | What is found                                                        | Why                                            |
//! |----------------------------------------------------------------------|------------------------------------------------|
//! | its folder or doze.hcl is gone, or on a disk that is not there       | there is nothing to start                      |
//! | a Mac would ask first whether doze may read the folder               | nobody is asked                                |
//! | doze.hcl does not load                                               | there is nothing to start                      |
//! | its state is in another folder by now, or the folder is a copy's     | `doze up` asks whose data it is                |
//! | doze.hcl, a value it reads or a pin of doze.lock is another one      | nobody has said yes to that (`doze up` does)   |
//! | the files of a module are not on this computer                       | nothing is downloaded                          |
//! | a reset, a restore or a move of its data was cut off                 | what finishes it may start the engine, or asks |
//!
//! A port that another program has by now is none of these: that block fails and says so, and the rest comes back.

use crate::cmd::drift;
use crate::ctx::Ctx;
use crate::stack::Stack;
use doze_config::Config;
use doze_config::inputs::Edited;
use doze_daemon::{ctl, started_pins};
use doze_fetch::lock::Lock;
use doze_fetch::modules::Modules;
use doze_fetch::registry::source::Source;
use std::path::Path;

/// The project's file is there to be read.
pub(super) fn is_there(ctx: &Ctx<'_>, config: &Path) -> Result<(), String> {
    let who = ctx.host.exe().zip(ctx.person());
    let who = who.filter(|_| cfg!(target_os = "macos"));
    if let Some(place) = who.and_then(|(exe, person)| asked_about(&exe, &person, config)) {
        return Err(format!(
            "macOS would ask first whether doze may read your {place}"
        ));
    }
    if config.exists() {
        return Ok(());
    }
    let folder = config.parent().unwrap_or(config);
    let shown = folder.display();
    Err(if folder.is_dir() {
        format!("there is no {} any more", config.display())
    } else if doze_projects::away::gone(&folder.to_string_lossy()) {
        format!("its folder {shown} is gone")
    } else {
        format!("its folder {shown} is on a disk that was not there")
    })
}

/// The folders macOS asks about for each program that reads them the first time, by what it calls them. Doze.app was asked
/// already: it reads each project it lists. A `doze` alone was not, for in a terminal it is the terminal that is asked.
const ASKED_ABOUT: [(&str, &str); 4] = [
    ("Desktop", "Desktop folder"),
    ("Documents", "Documents folder"),
    ("Downloads", "Downloads folder"),
    ("Library/Mobile Documents", "iCloud Drive"),
];

/// What macOS would ask about before the program `exe` may read `config`, `person` being the person's own folder.
fn asked_about(exe: &Path, person: &Path, config: &Path) -> Option<&'static str> {
    if exe.to_string_lossy().contains(".app/Contents/MacOS/") {
        return None;
    }
    // Not resolved: that would read them.
    let mut all = ASKED_ABOUT.iter();
    let place = all.find(|(dir, _)| config.starts_with(person.join(dir)));
    place
        .map(|(_, called)| *called)
        .or_else(|| config.starts_with("/Volumes").then_some("disk"))
}

/// Whether the daemon of `stack`, whose record is in the state folder `dir`, may be started.
pub(super) fn may_start(ctx: &Ctx<'_>, stack: &Stack, dir: &Path) -> Result<(), String> {
    let cfg = stack.loader.shape(&stack.project).map_err(|d| {
        let place = d.span.as_ref().map(|s| format!(" (line {})", s.line));
        format!(
            "doze.hcl does not load{}: {}",
            place.unwrap_or_default(),
            super::said(&d)
        )
    })?;
    if stack.key.dir() != dir {
        return Err("doze.hcl keeps its data in another folder now".into());
    }
    stack.fits(&cfg).map_err(|d| super::said(&d))?;
    as_it_ran(stack, &cfg)?;
    modules_here(ctx, stack, &cfg)?;
    doze_daemon::asleep::unfinished(&cfg).map_or(Ok(()), Err)
}

/// Everything a person has said yes to by an earlier start is as it was then.
fn as_it_ran(stack: &Stack, cfg: &Config) -> Result<(), String> {
    let run = stack.run_dir();
    let Some(then) = ctl::inputs(&run) else {
        return Err("doze has no note of what doze.hcl said when it ran".into());
    };
    let edited = Edited::between(&then, &cfg.inputs);
    // A comment is no other project.
    let same = || {
        ctl::blocks(&run).is_some_and(|b| b == cfg.block_fingerprints())
            && ctl::settings(&run).is_some_and(|s| s == cfg.setting_prints())
    };
    if !edited.is_none() && !same() {
        return Err(match edited.variables.as_slice() {
            [first, ..] if !edited.files => {
                format!("the variable {first} is not what it was when it ran")
            }
            _ => "doze.hcl was edited since it ran".into(),
        });
    }
    let declared = drift::module_sources(cfg);
    let pins = started_pins::started(&run).unwrap_or_default();
    let moved = started_pins::moved(&pins, &started_pins::in_lock(&stack.project.lock()));
    let mut moved = moved.into_iter().filter(|(s, ..)| declared.contains(s));
    match moved.next() {
        Some((source, then, now)) => Err(format!(
            "doze.lock has {source} {now} now, and it ran with {then}"
        )),
        None => Ok(()),
    }
}

/// No module has to be downloaded.
fn modules_here(ctx: &Ctx<'_>, stack: &Stack, cfg: &Config) -> Result<(), String> {
    let sources = drift::module_sources(cfg);
    if sources.is_empty() {
        return Ok(());
    }
    let lock = Lock::load(&stack.project.lock()).map_err(|e| format!("doze.lock: {e}"))?;
    let modules = Modules {
        registry: ctx.registry.clone(),
        home: ctx.home.clone(),
        triple: crate::platform::triple(),
        protocol: i64::from(doze_module_proto::version::CURRENT.major),
        doze: crate::ctx::VERSION.into(),
    };
    for source in &sources {
        let here = Source::parse(source).is_some_and(|s| modules.is_here(&s, &lock));
        if !here {
            return Err(format!(
                "the files of the module {source} are not on this computer"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_asks_about_a_program_alone_and_not_about_the_app() {
        let (doze, person) = (Path::new("/opt/homebrew/bin/doze"), Path::new("/Users/me"));
        let app = Path::new("/Applications/Doze.app/Contents/MacOS/doze-app");
        for (config, asks) in [
            ("/Users/me/code/shop/doze.hcl", None),
            ("/Users/me/Desktops/doze.hcl", None),
            ("/Users/you/Desktop/doze.hcl", None),
            ("/Users/me/Desktop/shop/doze.hcl", Some("Desktop folder")),
            ("/Users/me/Documents/doze.hcl", Some("Documents folder")),
            (
                "/Users/me/Downloads/shop/doze.hcl",
                Some("Downloads folder"),
            ),
            (
                "/Users/me/Library/Mobile Documents/x/doze.hcl",
                Some("iCloud Drive"),
            ),
            ("/Volumes/usb/shop/doze.hcl", Some("disk")),
        ] {
            assert_eq!(asked_about(doze, person, Path::new(config)), asks);
            assert_eq!(asked_about(app, person, Path::new(config)), None);
        }
    }
}
