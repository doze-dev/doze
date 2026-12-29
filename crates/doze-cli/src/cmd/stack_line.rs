//! The stack's name in doze.hcl, changed by doze: the containers of a project keep their data under it, so data that goes on
//! in a folder with another name takes the name along ([`super::taken_data`]). Only on a person's word, who was told, and
//! the way back takes it out again.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use doze_config::Config;
use doze_config::stack_line::{self, No};
use doze_projects::half_way::{Kind, Line, Plan};
use doze_projects::moved::Wrote;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// What is to be written in the file with the line, or taken out again. It is done with the folders, for what stops half way
/// goes on as a whole ([`doze_projects::half_way`]).
#[derive(Debug)]
pub(crate) struct Change {
    pub(crate) file: PathBuf,
    /// What `stack` says then; empty: nothing.
    pub(crate) name: String,
    pub(crate) wrote: Wrote,
}

pub(crate) use doze_config::stack_line::line;

impl Change {
    /// The stack of `cfg` is called `name` from then on.
    ///
    /// # Errors
    /// The line cannot be written. Nothing was.
    pub(crate) fn naming(ctx: &Ctx<'_>, cfg: &Config, name: &str) -> Result<Change, Diagnostic> {
        let (file, shown) = file(ctx, cfg);
        let new = read(&file).map_err(No::File);
        let new = new.and_then(|was| stack_line::write(&was, name));
        let new = new.map_err(|why| {
            let by_hand = match &why {
                No::Env(var) => format!("put {var}={name} in .env, or where {var} is set"),
                No::Made => format!("make it come out as {name:?}"),
                No::File(_) => format!("write {} in it", line(name)),
            };
            unwritable(&shown, &why)
                .note(format!(
                    "the project's containers keep their data under the name {name}, so doze.hcl has to say it"
                ))
                .note("nothing was moved, and nothing was started")
                .fix(format!("{by_hand}, then doze up --take-data"))
        })?;
        Ok(Change {
            file,
            name: name.to_owned(),
            wrote: Wrote {
                name: name.to_owned(),
                before: new.before,
                added: new.added,
            },
        })
    }

    /// What `wrote` says was written, taken out again; `None`: a person changed it since.
    ///
    /// # Errors
    /// It cannot be. Nothing was changed.
    pub(crate) fn undoing(
        ctx: &Ctx<'_>,
        cfg: &Config,
        wrote: &Wrote,
    ) -> Result<Option<Change>, Diagnostic> {
        let (file, shown) = file(ctx, cfg);
        let old = read(&file).map_err(No::File);
        let old = old.and_then(|was| stack_line::undo(&was, &wrote.name, how(wrote)));
        let old = old.map_err(|why| {
            let by_hand = match &wrote.before {
                Some(before) => format!("write stack = {before} in it"),
                None => format!("take {} out of it", line(&wrote.name)),
            };
            unwritable(&shown, &why)
                .note("nothing was moved, and nothing was started")
                .fix(format!("{by_hand}, then doze up --give-data-back"))
        })?;
        Ok(old.map(|old| Change {
            file,
            name: old.name,
            wrote: wrote.clone(),
        }))
    }
}

fn how(wrote: &Wrote) -> (Option<&str>, Option<&str>) {
    (wrote.before.as_deref(), wrote.added.as_deref())
}

/// Has `wrote` in `file`, or takes it out: what a move of folders does with the file ([`Line`]).
///
/// # Errors
/// It cannot be written, or a person gave the stack another name meanwhile. It is as it was.
pub(crate) fn put(file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
    let shown = doze_os::fs::shown(file);
    let failed = |why: String| format!("{shown} cannot be written: {why}");
    let was = read(file).map_err(failed)?;
    let old = stack_line::undo(&was, &wrote.name, how(wrote)).map_err(|e| failed(e.to_string()))?;
    let new = match (line, old) {
        (Line::In, Some(_)) | (Line::Out, None) => return Ok(()),
        (Line::Out, Some(old)) => old.text,
        (Line::In, None) => {
            let new = stack_line::write(&was, &wrote.name).map_err(|e| failed(e.to_string()))?;
            if new.before != wrote.before {
                return Err(format!(
                    "{shown} was edited meanwhile: it has another `stack`"
                ));
            }
            new.text
        }
    };
    replace(file, &new).map_err(|e| failed(e.to_string()))
}

/// What `plan` did to the file, for a person; `None`: nothing.
pub(crate) fn said(ctx: &Ctx<'_>, plan: &Plan) -> Option<String> {
    let (file, wrote) = plan.line()?;
    let shown = crate::project::shown(file, &ctx.cwd);
    Some(match (plan.kind, &wrote.before) {
        (Kind::Take, _) => format!(
            "wrote {} in {shown}. Whoever else has this project gets that line with the file: commit it only if the name is \
             right for everybody",
            line(&wrote.name)
        ),
        (Kind::GiveBack, None) => format!("took {} out of {shown}", line(&wrote.name)),
        (Kind::GiveBack, Some(before)) => format!("wrote stack = {before} in {shown} again"),
    })
}

fn unwritable(shown: &str, why: &No) -> Diagnostic {
    let what = format!("doze cannot change the stack's name in {shown}: {why}");
    Diagnostic::new(ids::CONFIG_UNWRITABLE, what)
}

/// Where the stack's name is written, or would be: a config may be several files.
fn file(ctx: &Ctx<'_>, cfg: &Config) -> (PathBuf, String) {
    let file = match &cfg.places.stack {
        Some(at) => ctx.cwd.join(&*at.file),
        None => main_file(ctx.cwd.join(&cfg.path)),
    };
    let shown = crate::project::shown(&file, &ctx.cwd);
    (file, shown)
}

/// `config`, or of a folder that is one its doze.hcl, else its first file.
fn main_file(config: PathBuf) -> PathBuf {
    if !config.is_dir() {
        return config;
    }
    let own = config.join(crate::project::CONFIG);
    if own.is_file() {
        return own;
    }
    let all = std::fs::read_dir(&config).into_iter().flatten().flatten();
    let all = all.map(|e| e.path());
    let first = all
        .filter(|p| p.extension().is_some_and(|x| x == "hcl"))
        .min();
    first.unwrap_or(own)
}

/// The text of `file`, which a person may change.
fn read(file: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    // Opened as one that writes does, and not written.
    let opened = std::fs::OpenOptions::new().write(true).open(file);
    opened.map(|_| text).map_err(|e| e.to_string())
}

/// Puts `text` in the place of what is in `file`, whole or not at all: a person wrote it, and there may be no copy. A link
/// stays one, and nobody can read the new file, not for a moment, who could not read the old one.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let file = std::fs::canonicalize(file)?;
    let beside = file.with_extension(format!("hcl.doze-{}", std::process::id()));
    let written = || {
        let mut new = beside_it(&beside, &std::fs::metadata(&file)?.permissions())?;
        new.write_all(text.as_bytes())?;
        new.sync_all()?;
        drop(new);
        std::fs::rename(&beside, &file)
    };
    // What a doze that was killed left there.
    let _ = std::fs::remove_file(&beside);
    written().inspect_err(|_| {
        let _ = std::fs::remove_file(&beside);
    })
}

/// A new file that has `like` before anything is in it.
fn beside_it(path: &Path, like: &std::fs::Permissions) -> std::io::Result<std::fs::File> {
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        how.mode(like.mode() & 0o777);
    }
    let new = how.open(path)?;
    // What the umask took away.
    new.set_permissions(like.clone())?;
    Ok(new)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("doze-line-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn mode(file: &Path) -> u32 {
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777
    }

    /// From its first moment, not once it is written.
    #[test]
    fn the_new_file_is_never_more_open_than_the_old_one() {
        let dir = scratch("mode");
        for like in [0o600, 0o640, 0o644, 0o666] {
            let path = dir.join("new");
            beside_it(&path, &std::fs::Permissions::from_mode(like)).unwrap();
            assert_eq!(mode(&path), like);
            std::fs::remove_file(&path).unwrap();
            let file = dir.join("doze.hcl");
            std::fs::write(&file, "old").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(like)).unwrap();
            replace(&file, "new").unwrap();
            let text = std::fs::read_to_string(&file).unwrap();
            assert_eq!((text.as_str(), mode(&file)), ("new", like));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Done twice is done once, both ways; and a name that a person wrote meanwhile is not written over.
    #[test]
    fn a_line_goes_in_and_out_however_often_it_is_said() {
        let dir = scratch("twice");
        let file = dir.join("doze.hcl");
        let text = || std::fs::read_to_string(&file).unwrap();
        for old in [
            "home = \"/h\"\napp \"w\" {}\n",
            "stack = \"bob's app\" # ours\n",
        ] {
            std::fs::write(&file, old).unwrap();
            let new = stack_line::write(old, "shop").unwrap();
            let wrote = Wrote {
                name: "shop".into(),
                before: new.before,
                added: new.added,
            };
            for (line, is) in [(Line::In, new.text.as_str()), (Line::Out, old)] {
                put(&file, &wrote, line).unwrap();
                assert_eq!(text(), is);
                put(&file, &wrote, line).unwrap();
                assert_eq!(text(), is);
            }
            std::fs::write(&file, "stack = \"mine\"\n").unwrap();
            assert!(put(&file, &wrote, Line::In).is_err());
            put(&file, &wrote, Line::Out).unwrap();
            assert_eq!(text(), "stack = \"mine\"\n");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
