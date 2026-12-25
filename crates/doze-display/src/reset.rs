//! What a reset of a container deletes and what it leaves, in words: the same for the question before it, the dry run
//! and the line after it, on every surface. The daemon says the facts ([`Reset`]); nothing here guesses at them.

use crate::dialog::Fact;
use crate::format::tilde;
use crate::look::Tone;

/// One thing a reset deletes, or leaves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResetItem {
    /// `container`, `volume`, `unnamed volume` or `folder`.
    pub what: String,
    /// The engine's name for it, or the folder's path.
    pub name: String,
    /// The bytes it holds; 0: not known.
    pub bytes: i64,
    /// Why it is left, or goes when doze.hcl does not name it; empty when there is nothing to say.
    pub why: String,
}

impl ResetItem {
    /// Its name as a line has room for: an unnamed volume's 64 digits cut to 12, as `docker volume ls` readers know
    /// them, and a folder under `home` with a `~`.
    #[must_use]
    pub fn short(&self, home: Option<&str>) -> String {
        match self.what.as_str() {
            "unnamed volume" => self.name.chars().take(12).collect(),
            "folder" => tilde(&self.name, home).into_owned(),
            _ => self.name.clone(),
        }
    }

    /// `volume shop-db-data`.
    #[must_use]
    pub fn said(&self, home: Option<&str>) -> String {
        format!("{} {}", self.what, self.short(home))
    }

    /// The same with why: `folder ~/shop/seed (a folder of this machine)`.
    fn explained(&self, home: Option<&str>) -> String {
        if self.why.is_empty() {
            self.said(home)
        } else {
            format!("{} ({})", self.said(home), self.why)
        }
    }
}

/// What a reset of a container would do, or did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reset {
    pub deletes: Vec<ResetItem>,
    /// What the block uses that is not the block's to delete, each with why.
    pub leaves: Vec<ResetItem>,
    /// The tasks that ran against the old data. They run again when they are next needed, if it starts `empty`; if not,
    /// only when asked for.
    pub again: Vec<String>,
    /// What is awake and needs one of `again`: they run when it is restarted.
    pub restart: Vec<String>,
    /// The tasks that are done and reached the old data only through an app. They stay done, though it starts `empty`, and
    /// run only when asked for.
    pub through: Vec<String>,
    /// It starts empty. Not so when something it writes to is left: its old data may be in it.
    pub empty: bool,
    /// Why a reset would delete nothing now; empty when it can go ahead.
    pub refused: String,
}

impl Reset {
    /// The names a person agrees to lose when they say yes to this.
    #[must_use]
    pub fn agreed(&self) -> Vec<String> {
        self.deletes.iter().map(|i| i.name.clone()).collect()
    }

    /// What is deleted, joined: `container shop-db, volume shop-db-data`; empty when there is nothing.
    #[must_use]
    pub fn deletes_said(&self, home: Option<&str>) -> String {
        let all: Vec<String> = self.deletes.iter().map(|i| i.explained(home)).collect();
        all.join(", ")
    }

    /// What is left, each with why: `folder ~/shop/seed (a folder of this machine)`; empty when there is nothing.
    #[must_use]
    pub fn leaves_said(&self, home: Option<&str>) -> String {
        let all: Vec<String> = self.leaves.iter().map(|i| i.explained(home)).collect();
        all.join(", ")
    }

    /// How the next wake finds it, and the tasks that ran against the old data: `the next wake starts it empty, and
    /// migrate runs again when it is next needed`; then those that a person has to run.
    #[must_use]
    pub fn next_said(&self) -> String {
        match self.through_said() {
            Some(through) => format!("{}; {through}", self.wake_said()),
            None => self.wake_said(),
        }
    }

    /// The tasks that stay done though the data they reached is gone: `seed reached it through an app, so it does not run
    /// again by itself: \`doze task seed\` runs it`. `None`: there is none.
    #[must_use]
    pub fn through_said(&self) -> Option<String> {
        let (all, one) = (&self.through, self.through.len() == 1);
        let not = if one {
            "it does not run again by itself"
        } else {
            "they do not run again by themselves"
        };
        (!all.is_empty()).then(|| {
            format!(
                "{} reached its old data through an app, so {not}: {}",
                all.join(", "),
                runs_them(all)
            )
        })
    }

    fn wake_said(&self) -> String {
        if !self.empty {
            let start = "the next wake starts it on what is left; its old data may be there";
            return match self.again.as_slice() {
                [] => start.to_owned(),
                all => format!(
                    "{start}, so {} not run again by {}: {}",
                    does(all, "does", "do"),
                    if all.len() == 1 {
                        "itself"
                    } else {
                        "themselves"
                    },
                    runs_them(all)
                ),
            };
        }
        let mut out = "the next wake starts it empty".to_owned();
        if !self.again.is_empty() {
            let (runs, is) = (does(&self.again, "runs", "run"), self.again.len() == 1);
            let needed = if is { "it is" } else { "they are" };
            out.push_str(&format!(", and {runs} again when {needed} next needed"));
        }
        if !self.restart.is_empty() {
            out.push_str(&format!(
                "; {} awake already: `doze restart {}` runs {} now",
                does(&self.restart, "is", "are"),
                self.restart.join(" "),
                if self.again.len() == 1 { "it" } else { "them" }
            ));
        }
        out
    }

    /// The line after a reset, following the instance's name: what went, what is left and why, what comes next. It begins
    /// with "not emptied" when its old data may still be there.
    #[must_use]
    pub fn done(&self, home: Option<&str>) -> String {
        let did = if self.empty { "reset" } else { "not emptied" };
        let mut out = if self.deletes.is_empty() {
            format!("{did} — there was nothing to delete")
        } else {
            format!("{did} — deleted {}", self.deletes_said(home))
        };
        if !self.leaves.is_empty() {
            out.push_str(&format!("; left {}", self.leaves_said(home)));
        }
        out.push_str(&format!("; {}", self.next_said()));
        out
    }

    /// The end of the line about a reset finished later than it was asked for: what went first is not known by then.
    #[must_use]
    pub fn finished(&self) -> String {
        let left = match self.leaves_said(None) {
            none if none.is_empty() => none,
            some => format!("; left {some}"),
        };
        format!(
            "its container and its own volumes are removed{left}; {}",
            self.next_said()
        )
    }

    /// The rows of the question before the reset of `name`: what it deletes, what it leaves, what it stops, what
    /// happens then, and that there is no way back.
    #[must_use]
    pub fn facts(&self, name: &str, home: Option<&str>) -> Vec<Fact> {
        let fact = |key: &'static str, text: String, tone: Tone| Fact { key, text, tone };
        let deletes = match self.deletes_said(home) {
            none if none.is_empty() => "there is nothing to delete".to_owned(),
            all => all,
        };
        let mut facts = vec![fact("deletes", deletes, Tone::Bright)];
        if !self.leaves.is_empty() {
            facts.push(fact("leaves", self.leaves_said(home), Tone::Text));
        }
        facts.push(fact("stops", format!("{name} if it is awake"), Tone::Text));
        facts.push(fact("then", self.wake_said(), Tone::Text));
        if let Some(through) = self.through_said() {
            facts.push(fact("by hand", through, Tone::Text));
        }
        facts.push(fact(
            "way back",
            "none. There is no snapshot.".to_owned(),
            Tone::Warn,
        ));
        facts
    }
}

/// `migrate runs`, `migrate, seed run`.
fn does(all: &[String], one: &str, many: &str) -> String {
    format!(
        "{} {}",
        all.join(", "),
        if all.len() == 1 { one } else { many }
    )
}

/// The command that runs tasks which do not run by themselves: `doze task` takes one.
fn runs_them(tasks: &[String]) -> String {
    match tasks {
        [one] => format!("`doze task {one}` runs it"),
        _ => "`doze task <name>` runs one".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(what: &str, name: &str, why: &str) -> ResetItem {
        ResetItem {
            what: what.into(),
            name: name.into(),
            why: why.into(),
            ..ResetItem::default()
        }
    }

    #[test]
    fn the_line_after_a_reset_names_what_went_what_stays_and_what_runs_again() {
        let mut r = Reset {
            deletes: vec![
                item("container", "shop-db", ""),
                item("volume", "shop-db-data", ""),
                item("unnamed volume", &"ab".repeat(32), ""),
            ],
            leaves: vec![item(
                "folder",
                "/Users/a/shop/seed",
                "a folder of this machine",
            )],
            again: vec!["migrate".into(), "seed".into()],
            empty: true,
            ..Reset::default()
        };
        assert_eq!(
            r.done(Some("/Users/a")),
            "reset — deleted container shop-db, volume shop-db-data, unnamed volume abababababab; left folder ~/shop/seed (a folder of this machine); the next wake starts it empty, and migrate, seed run again when they are next needed"
        );
        r = Reset {
            leaves: r.leaves,
            ..Reset::default()
        };
        assert_eq!(
            r.done(None),
            "not emptied — there was nothing to delete; left folder /Users/a/shop/seed (a folder of this machine); the next wake starts it on what is left; its old data may be there"
        );
    }

    /// The tasks run when something that needs them next starts, which what is awake already does not: it is named. With
    /// old data perhaps there still, they are not said to run at all.
    #[test]
    fn what_comes_next_says_when_the_tasks_run_and_what_has_to_be_restarted_for_it() {
        let said = |again: &[&str], restart: &[&str], empty: bool| {
            let all = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect();
            Reset {
                again: all(again),
                restart: all(restart),
                empty,
                ..Reset::default()
            }
            .next_said()
        };
        assert_eq!(said(&[], &[], true), "the next wake starts it empty");
        assert_eq!(
            said(&["migrate"], &["api"], true),
            "the next wake starts it empty, and migrate runs again when it is next needed; api is awake already: `doze restart api` runs it now"
        );
        assert_eq!(
            said(&["migrate", "seed"], &["api", "web"], true),
            "the next wake starts it empty, and migrate, seed run again when they are next needed; api, web are awake already: `doze restart api web` runs them now"
        );
        assert_eq!(
            said(&["migrate"], &[], false),
            "the next wake starts it on what is left; its old data may be there, so migrate does not run again by itself: `doze task migrate` runs it"
        );
        assert_eq!(
            said(&["migrate", "seed"], &[], false),
            "the next wake starts it on what is left; its old data may be there, so migrate, seed do not run again by themselves: `doze task <name>` runs one"
        );
    }

    /// A task that filled the data through an app is never run by itself, and is always named with the way to run it: in
    /// the question (a row of its own), and in the line after.
    #[test]
    fn a_task_that_went_through_an_app_is_named_with_the_command_that_runs_it() {
        let of = |through: &[&str]| Reset {
            again: vec!["migrate".into()],
            through: through.iter().map(|n| (*n).to_owned()).collect(),
            empty: true,
            ..Reset::default()
        };
        let one = "seed reached its old data through an app, so it does not run again by itself: `doze task seed` runs it";
        let facts = of(&["seed"]).facts("db", None);
        let row = |key: &str| facts.iter().find(|f| f.key == key).map(|f| f.text.clone());
        assert_eq!(row("by hand").as_deref(), Some(one));
        let then = "the next wake starts it empty, and migrate runs again when it is next needed";
        assert_eq!(row("then").as_deref(), Some(then));
        assert!(
            of(&["seed"])
                .done(None)
                .ends_with(&format!("; {then}; {one}"))
        );
        assert_eq!(
            of(&["demo", "seed"]).through_said().as_deref(),
            Some(
                "demo, seed reached its old data through an app, so they do not run again by themselves: `doze task <name>` runs one"
            )
        );
        assert_eq!(of(&[]).through_said(), None);
    }

    #[test]
    fn a_volume_that_goes_for_a_reason_of_its_own_says_it() {
        let r = Reset {
            deletes: vec![
                item("volume", "shop-db-data", ""),
                item("volume", "shop-db-old", "doze.hcl no longer names it"),
            ],
            ..Reset::default()
        };
        assert_eq!(
            r.deletes_said(None),
            "volume shop-db-data, volume shop-db-old (doze.hcl no longer names it)"
        );
    }

    #[test]
    fn the_question_leaves_out_the_row_of_what_is_left_when_nothing_is() {
        let keys = |r: &Reset| -> Vec<&str> { r.facts("db", None).iter().map(|f| f.key).collect() };
        let all = Reset {
            leaves: vec![item("volume", "x", "why")],
            ..Reset::default()
        };
        assert_eq!(
            keys(&all),
            ["deletes", "leaves", "stops", "then", "way back"]
        );
        assert_eq!(
            keys(&Reset::default()),
            ["deletes", "stops", "then", "way back"]
        );
    }
}
