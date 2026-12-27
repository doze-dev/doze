//! What to do, in order, when a backup cannot go where it is to go as things are. Each list works to the letter
//! (`tests/restore_steps_by_hand.rs` types it), and nothing in it deletes data before the step that needs it gone.
//!
//! A shared container that another project uses too is changed for all of them, and by `--change-shared` alone: so their
//! doze.hcl has the same image, and none of them runs while the data of the one goes and that of the other comes.

use super::typed_with;
use crate::cli::data::Restore;
use crate::cmd::backup::{Block, listed};
use std::path::Path;

pub(super) struct Steps<'a> {
    b: &'a Block,
    a: &'a Restore,
    /// The other projects that use it.
    others: Vec<String>,
}

impl<'a> Steps<'a> {
    pub(super) fn of(b: &'a Block, a: &'a Restore, project: &Path) -> Steps<'a> {
        let others = if b.shared.is_empty() {
            Vec::new()
        } else {
            b.others(project)
        };
        Steps { b, a, others }
    }

    fn theirs(&self) -> bool {
        !self.others.is_empty()
    }

    fn down(&self) -> String {
        match self.theirs() {
            true => format!("doze down here and in {}", listed(&self.others)),
            false => "doze down".into(),
        }
    }

    fn restore(&self) -> String {
        typed_with(self.a, self.a.change_shared || self.theirs())
    }

    fn image(&self, image: &str) -> String {
        match self.theirs() {
            true => format!(
                "image = \"{image}\" for {} in doze.hcl, here and in {}",
                self.b.shared,
                listed(&self.others)
            ),
            false => format!("image = \"{image}\" in doze.hcl"),
        }
    }

    /// doze.hcl has the image of the data, `image`, and another one runs.
    pub(super) fn to_have(&self, image: &str) -> String {
        if !self.theirs() {
            return format!("{}, then {}", self.down(), self.restore());
        }
        [
            self.image(image),
            self.down(),
            self.restore(),
            format!("doze up, here and in {}", listed(&self.others)),
        ]
        .join(" · ")
    }

    /// The data is of `was`, and is to go on under `is`.
    pub(super) fn to_move_over(&self, was: &str, is: &str) -> String {
        let reset = match self.b.shared.as_str() {
            "" => format!("doze reset {} -y", self.b.name),
            shared => format!("doze containers reset {shared} -y"),
        };
        let mut all = vec![
            self.image(was),
            self.down(),
            self.restore(),
            "doze up".into(),
            "a dump with the database's own tool".into(),
            self.image(is),
            "doze down".into(),
            reset,
        ];
        match self.theirs() {
            true => all.extend([
                "doze up --change-shared".into(),
                "the dump into it".into(),
                format!("doze up in {}", listed(&self.others)),
            ]),
            false => all.extend(["doze up".into(), "the dump into it".into()]),
        }
        all.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(shared: &str, others: &[&str]) -> Vec<String> {
        let mut b = Block::for_tests("db", "container", "postgres:17");
        b.shared = shared.into();
        let project = |name: &&str| doze_control::ShareProject {
            name: (*name).into(),
            dir: format!("/{name}"),
        };
        b.data.used_by = others.iter().map(project).collect();
        let a = Restore {
            names: vec!["db".into()],
            from: None,
            undo: false,
            shared: false,
            change_shared: false,
            any_version: false,
            dry: crate::cli::args::DryRun { dry_run: false },
        };
        let all = Steps::of(&b, &a, Path::new("/here")).to_move_over("postgres:16", "postgres:17");
        all.split(" · ").map(str::to_owned).collect()
    }

    /// 17 starts on no volume that 16 made, and nothing of the old program runs when that goes.
    #[test]
    fn the_old_volume_goes_between_the_two_programs() {
        let own = [
            "image = \"postgres:16\" in doze.hcl",
            "doze down",
            "doze restore db",
            "doze up",
            "a dump with the database's own tool",
            "image = \"postgres:17\" in doze.hcl",
            "doze down",
            "doze reset db -y",
            "doze up",
            "the dump into it",
        ];
        assert_eq!(steps("", &[]), own);
        let mut alone = own;
        alone[7] = "doze containers reset pg -y";
        assert_eq!(steps("pg", &[]), alone);
        let two = [
            "image = \"postgres:16\" for pg in doze.hcl, here and in market",
            "doze down here and in market",
            "doze restore --change-shared db",
            "doze up",
            "a dump with the database's own tool",
            "image = \"postgres:17\" for pg in doze.hcl, here and in market",
            "doze down",
            "doze containers reset pg -y",
            "doze up --change-shared",
            "the dump into it",
            "doze up in market",
        ];
        assert_eq!(steps("pg", &["market"]), two);
    }
}
