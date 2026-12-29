//! Whether a project that ran before a restart may start again with nobody there, and why not:
//!
//! | What is found                                                        | Why                                            |
//! |----------------------------------------------------------------------|------------------------------------------------|
//! | its folder or doze.hcl is gone, or on a disk that is not there       | there is nothing to start                      |
//! | a Mac would ask first whether doze may read the folder               | nobody is asked                                |
//! | its folder does not answer (a network disk that hangs)               | the projects after it do not wait for it       |
//! | doze.hcl does not load                                               | there is nothing to start                      |
//! | its state is in another folder by now, or the folder is a copy's     | `doze up` asks whose data it is                |
//! | doze.hcl, a value it reads or a pin of doze.lock is another one      | nobody has said yes to that (`doze up` does)   |
//! | the env_file of a container gives it other variables                 | it would be made again, and nobody said yes    |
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
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// The project of `config` is there to be read. It is started with that, or with its folder (`starts`).
pub(super) fn is_there(ctx: &Ctx<'_>, config: &Path, starts: &Path) -> Result<(), String> {
    let who = ctx.host.exe().zip(ctx.person());
    let who = who.filter(|_| cfg!(target_os = "macos"));
    let (config, starts) = (config.to_path_buf(), starts.to_path_buf());
    let folder = config.parent().unwrap_or(&config).display().to_string();
    let look = move || is_there_for(who, &config, &starts);
    crate::cmd::folder_away::within(look)
        .unwrap_or_else(|| Err(format!("its folder {folder} does not answer")))
}

fn is_there_for(
    who: Option<(PathBuf, PathBuf)>,
    config: &Path,
    starts: &Path,
) -> Result<(), String> {
    if let Some(place) = who.and_then(|(exe, person)| asked_about(&exe, &person, config)) {
        return Err(format!(
            "macOS would ask first whether doze may read your {place}"
        ));
    }
    // Read, for the system may know that a file is there and its disk answer nothing any more.
    let reads = match starts.is_dir() {
        true => std::fs::read_dir(starts).is_ok(),
        false => std::fs::read(starts).is_ok() || starts.exists(),
    };
    if reads {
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
    // Those of the person's folder are reached by its other name too, where it is a link itself.
    let mut persons = vec![person.to_path_buf()];
    persons.extend(std::fs::canonicalize(person));
    let is_in = |at: &Path| {
        let mut all = ASKED_ABOUT.iter();
        let place = all.find(|(dir, _)| persons.iter().any(|p| is_under(at, &p.join(dir))));
        place.map(|(_, called)| *called)
    };
    follow(config, &is_in)
}

/// How many links are followed before it is a circle, as the system counts.
const LINKS: usize = 40;

/// The first place on the way to `path` that `is_in` knows, or `disk` for another one than the system's. Links are followed
/// one part of the path at a time, and nothing in such a place is looked at: a look is what macOS asks about.
fn follow(path: &Path, is_in: &dyn Fn(&Path) -> Option<&'static str>) -> Option<&'static str> {
    let mut left: VecDeque<OsString> = parts(path);
    let (mut at, mut links) = (PathBuf::from("/"), 0);
    while let Some(part) = left.pop_front() {
        if part == ".." {
            at.pop();
            continue;
        }
        at.push(part);
        if let Some(place) = is_in(&at) {
            return Some(place);
        }
        let Ok(to) = std::fs::read_link(&at) else {
            if at
                .parent()
                .is_some_and(|dir| is_under(dir, Path::new("/Volumes")))
            {
                return Some("disk");
            }
            // The system's own disk, by its other name.
            if is_under(&at, Path::new("/System/Volumes/Data")) {
                at = PathBuf::from("/");
            }
            continue;
        };
        links += 1;
        if links > LINKS {
            return None;
        }
        at.pop();
        if to.is_absolute() {
            at = PathBuf::from("/");
        }
        for part in parts(&to).into_iter().rev() {
            left.push_front(part);
        }
    }
    None
}

fn parts(path: &Path) -> VecDeque<OsString> {
    let all = path.components().filter_map(|c| match c {
        Component::Normal(p) => Some(p.to_owned()),
        Component::ParentDir => Some(OsString::from("..")),
        _ => None,
    });
    all.collect()
}

/// Whether `at` is `dir` or in it. A Mac's disk takes `desktop` for `Desktop`.
fn is_under(at: &Path, dir: &Path) -> bool {
    let same = |a: &OsStr, b: &OsStr| a.eq_ignore_ascii_case(b);
    let mut at = at.components();
    dir.components().all(|d| {
        at.next()
            .is_some_and(|a| same(a.as_os_str(), d.as_os_str()))
    })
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
    // The prints of the blocks do not say it: `doze up` makes the container again for it, with a yes.
    if let Some(name) = edited.env_files.keys().next() {
        return Err(format!(
            "the env_file of {name} gives it other variables than when it ran"
        ));
    }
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
            ("/Users/me/desktop/shop/doze.hcl", Some("Desktop folder")),
            (
                "/System/Volumes/Data/Users/me/Documents/doze.hcl",
                Some("Documents folder"),
            ),
        ] {
            assert_eq!(asked_about(doze, person, Path::new(config)), asks);
            assert_eq!(asked_about(app, person, Path::new(config)), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_get_past_it() {
        use std::os::unix::fs::symlink;
        let person = std::env::temp_dir().join(format!("dz-asked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&person);
        let person = person.as_path();
        let code = person.join("code");
        for dir in [&person.join("Documents/shop"), &code.join("own")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        symlink(person.join("Documents/shop"), code.join("whole")).unwrap();
        symlink("../Documents", code.join("part")).unwrap();
        symlink("own", code.join("fine")).unwrap();
        symlink("whole", code.join("twice")).unwrap();
        symlink("circle", code.join("circle")).unwrap();
        // One that leads out again is not known, for what is in the folder is not looked at.
        symlink(&code, person.join("Documents/out")).unwrap();
        for (config, asks) in [
            ("code/own/doze.hcl", None),
            ("code/fine/doze.hcl", None),
            ("code/circle/doze.hcl", None),
            ("code/whole/doze.hcl", Some("Documents folder")),
            ("code/twice/doze.hcl", Some("Documents folder")),
            ("code/part/shop/doze.hcl", Some("Documents folder")),
            ("Documents/out/own/doze.hcl", Some("Documents folder")),
        ] {
            let doze = Path::new("/opt/homebrew/bin/doze");
            assert_eq!(
                asked_about(doze, person, &person.join(config)),
                asks,
                "{config}"
            );
        }
        std::fs::remove_dir_all(person).unwrap();
    }
}
