//! The stack's name in doze.hcl, changed by doze: the containers of a project keep their data under it, so data that goes on
//! in a folder with another name takes the name along ([`super::taken_data`]). Only on a person's word, who was told, and
//! the way back takes it out again.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use doze_config::Config;
use doze_config::stack_line::{self, Written};
use doze_projects::moved::Wrote;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The file with the line, as it is and as it will be.
#[derive(Debug)]
pub(crate) struct Change {
    file: PathBuf,
    shown: String,
    was: String,
    text: String,
    /// What `stack` says then; empty: nothing.
    pub(crate) name: String,
    /// For the way back.
    pub(crate) wrote: Wrote,
}

/// The line, as it is said.
pub(crate) fn line(name: &str) -> String {
    format!("stack = \"{name}\"")
}

impl Change {
    /// The stack of `cfg` is called `name` from then on.
    ///
    /// # Errors
    /// The line cannot be written. Nothing was.
    pub(crate) fn naming(ctx: &Ctx<'_>, cfg: &Config, name: &str) -> Result<Change, Diagnostic> {
        let (file, shown) = file(ctx, cfg);
        let new = read(&file).and_then(|was| stack_line::write(&was, name).map(|new| (was, new)));
        let (was, Written { text, before }) = new.map_err(|why| {
            let write = format!("write {} in it", line(name));
            unwritable(&shown, &why)
                .note(format!(
                    "the project's containers keep their data under the name {name}, so doze.hcl has to say it"
                ))
                .note("nothing was moved, and nothing was started")
                .fix(format!("{write}, then doze up --take-data"))
        })?;
        Ok(Change {
            file,
            shown,
            was,
            text,
            name: name.to_owned(),
            wrote: Wrote {
                name: name.to_owned(),
                before,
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
        let before = wrote.before.as_deref();
        let new = read(&file).and_then(|was| {
            stack_line::undo(&was, &wrote.name, before).map(|new| new.map(|new| (was, new)))
        });
        let new = new.map_err(|why| {
            let by_hand = match before {
                Some(before) => format!("write {} in it", line(before)),
                None => format!("take {} out of it", line(&wrote.name)),
            };
            unwritable(&shown, &why)
                .note("nothing was moved, and nothing was started")
                .fix(format!("{by_hand}, then doze up --give-data-back"))
        })?;
        Ok(new.map(|(was, text)| Change {
            file,
            shown,
            was,
            text,
            name: before.unwrap_or_default().to_owned(),
            wrote: wrote.clone(),
        }))
    }

    /// Writes it.
    ///
    /// # Errors
    /// It could not be, or the file was edited since it was looked at. It is as it was.
    pub(crate) fn write(&self) -> Result<(), String> {
        self.put(&self.was, &self.text)
    }

    /// The file as it was before [`Self::write`], unless it was edited since.
    pub(crate) fn back(&self) {
        let _ = self.put(&self.text, &self.was);
    }

    fn put(&self, from: &str, to: &str) -> Result<(), String> {
        if read(&self.file)? != from {
            return Err(format!("{} was edited meanwhile", self.shown));
        }
        replace(&self.file, to).map_err(|e| format!("{} cannot be written: {e}", self.shown))
    }

    /// What was done, for a person.
    pub(crate) fn said(&self) -> String {
        match self.name.is_empty() {
            true => format!("took {} out of {}", line(&self.wrote.name), self.shown),
            false => format!("wrote {} in {}", line(&self.name), self.shown),
        }
    }
}

fn unwritable(shown: &str, why: &str) -> Diagnostic {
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
/// stays one, and the file keeps who may read it.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let file = std::fs::canonicalize(file)?;
    let beside = file.with_extension(format!("hcl.doze-{}", std::process::id()));
    let written = || {
        let mut new = std::fs::File::create(&beside)?;
        new.write_all(text.as_bytes())?;
        new.set_permissions(std::fs::metadata(&file)?.permissions())?;
        new.sync_all()?;
        drop(new);
        std::fs::rename(&beside, &file)
    };
    written().inspect_err(|_| {
        let _ = std::fs::remove_file(&beside);
    })
}
