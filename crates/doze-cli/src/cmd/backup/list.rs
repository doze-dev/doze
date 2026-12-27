//! `doze backup --list`: the backups of the project here, by its stack's name, which a project in another folder may have too.

use super::{folder_of, listed, shown, size, taken_ago};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::stack::Stack;
use crate::table::Table;
use crate::view::View;
use doze_backup::shelf;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Serialize)]
pub struct Listing {
    pub(crate) folder: PathBuf,
    pub(crate) backups: Vec<One>,
}

#[derive(Debug, Serialize)]
pub(crate) struct One {
    file: PathBuf,
    /// When, RFC 3339; how long ago, for a person.
    taken: String,
    #[serde(skip)]
    ago: String,
    stored: u64,
    /// It is what a restore replaced.
    before_restore: bool,
    /// It is of a project in another folder that has the same name.
    of_another_folder: bool,
    blocks: Vec<String>,
    /// Why it cannot be restored.
    #[serde(skip_serializing_if = "String::is_empty")]
    broken: String,
}

pub(crate) fn list(ctx: &Ctx<'_>, mode: &Mode) -> Outcome {
    let stack = Stack::find(ctx, mode)?;
    let cfg = stack.loader.shape(&stack.project)?;
    let (name, project) = (cfg.stack(), folder_of(&cfg));
    let folder = shelf::folder(&ctx.home, &name);
    let all = shelf::all(&ctx.home, &name);
    let all =
        all.map_err(|e| Diagnostic::new(ids::HOME_UNUSABLE, format!("{}: {e}", folder.display())))?;
    let one = |f: shelf::Found| match (f.is_of(&project) == Some(false), f.opened) {
        (of_another_folder, Ok(o)) => One {
            of_another_folder,
            file: f.path,
            ago: taken_ago(ctx, &o.manifest),
            taken: o.manifest.taken,
            stored: f.bytes,
            before_restore: f.before_restore,
            blocks: o.manifest.blocks.into_iter().map(|b| b.name).collect(),
            broken: String::new(),
        },
        (of_another_folder, Err(why)) => One {
            of_another_folder,
            file: f.path,
            taken: String::new(),
            ago: String::new(),
            stored: f.bytes,
            before_restore: f.before_restore,
            blocks: Vec::new(),
            broken: why,
        },
    };
    Ok(Done::ok(View::Backups(Listing {
        folder,
        backups: all.into_iter().map(one).collect(),
    })))
}

impl Listing {
    pub(crate) fn human(&self, p: Paint) -> String {
        if self.backups.is_empty() {
            let none = p.dim("no backups of this project yet: doze backup makes one");
            return format!("{none}\n");
        }
        let mut t = Table::new(&["file", "taken", "size", "blocks"]);
        for b in &self.backups {
            let name = b.file.file_name().unwrap_or_default().to_string_lossy();
            let mut holds = match (b.broken.is_empty(), b.before_restore) {
                (false, _) => "cannot be restored: see --json".to_owned(),
                (true, true) => format!("{} (what a restore replaced)", listed(&b.blocks)),
                (true, false) => listed(&b.blocks),
            };
            if b.of_another_folder {
                holds.push_str(", of the project in another folder");
            }
            t.row(vec![
                name.into_owned(),
                b.ago.clone(),
                size(b.stored),
                holds,
            ]);
        }
        let its = self
            .backups
            .iter()
            .filter(|b| b.before_restore && !b.of_another_folder);
        let (files, bytes) = its.fold((0, 0), |(n, all), b| (n + 1, all + b.stored));
        let mut under = format!("in {}\n", shown(&self.folder));
        if files > 0 {
            under.push_str(&crate::cmd::restore::kept_said(files, bytes));
            under.push('\n');
        }
        format!("{}\n{}", t.draw(p), p.dim(&under))
    }
}
