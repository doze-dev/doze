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
    /// The tasks that ran against the old data, which run again at their next trigger.
    pub again: Vec<String>,
    /// It starts empty. Not so when all it writes to is left.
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

    /// How the next wake finds it, and what runs again: `the next wake starts it empty, and migrate runs again`.
    #[must_use]
    pub fn next_said(&self) -> String {
        let start = if self.empty {
            "the next wake starts it empty"
        } else {
            "the next wake starts it on the data that is left"
        };
        match self.again.as_slice() {
            [] => start.to_owned(),
            [one] => format!("{start}, and {one} runs again"),
            many => format!("{start}, and {} run again", many.join(", ")),
        }
    }

    /// The line after a reset, following the instance's name: what went, what is left and why, what comes next.
    #[must_use]
    pub fn done(&self, home: Option<&str>) -> String {
        let mut out = if self.deletes.is_empty() {
            "reset — there was nothing to delete".to_owned()
        } else {
            format!("reset — deleted {}", self.deletes_said(home))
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
            none if none.is_empty() => format!("nothing: {name} has not run yet"),
            all => all,
        };
        let mut facts = vec![fact("deletes", deletes, Tone::Bright)];
        if !self.leaves.is_empty() {
            facts.push(fact("leaves", self.leaves_said(home), Tone::Text));
        }
        facts.push(fact("stops", format!("{name} if it is awake"), Tone::Text));
        facts.push(fact("then", self.next_said(), Tone::Text));
        facts.push(fact(
            "way back",
            "none. There is no snapshot.".to_owned(),
            Tone::Warn,
        ));
        facts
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
            refused: String::new(),
        };
        assert_eq!(
            r.done(Some("/Users/a")),
            "reset — deleted container shop-db, volume shop-db-data, unnamed volume abababababab; left folder ~/shop/seed (a folder of this machine); the next wake starts it empty, and migrate, seed run again"
        );
        r = Reset {
            leaves: r.leaves,
            ..Reset::default()
        };
        assert_eq!(
            r.done(None),
            "reset — there was nothing to delete; left folder /Users/a/shop/seed (a folder of this machine); the next wake starts it on the data that is left"
        );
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
