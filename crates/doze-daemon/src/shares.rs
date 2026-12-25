//! Whether a stack can have the shared containers its doze.hcl asks for, as doze's daemon for them says. `doze up` asks before
//! it stops the daemon that runs the stack now: the new one asks the same as it reads doze.hcl.
//!
//! [`refusals`] changes nothing. [`change`] is for the settings of a container that other projects use too, once a person
//! agreed to change it for all of them.

use crate::share::{Hidden, asks, in_words};
use doze_config::Config;
use doze_control::{ShareAnswer, ShareAsk, ShareDiffers, ShareProject};
use std::fmt;
use std::path::{Path, PathBuf};

/// Why a stack cannot have a shared container as its doze.hcl asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Other projects use it with other settings.
    Differs {
        /// The block, as a person names it: `container "db"`.
        block: String,
        /// The shared container's name.
        name: String,
        /// Which projects, and which settings: never a value.
        differs: ShareDiffers,
        /// The project that asks.
        stack: String,
    },
    /// It cannot be had now.
    NotAvailable { block: String, why: String },
}

impl Refusal {
    /// What to do about it; empty when the sentence says all there is.
    #[must_use]
    pub fn fix(&self) -> String {
        match self {
            Refusal::Differs {
                name,
                differs,
                stack,
                ..
            } => in_words(differs).fix(name, stack),
            Refusal::NotAvailable { .. } => String::new(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Differs {
                block,
                name,
                differs,
                ..
            } => write!(f, "{block}: {}", in_words(differs).sentence(name)),
            Refusal::NotAvailable { block, why } => write!(f, "{block}: {why}"),
        }
    }
}

/// Why `cfg` (read without asking anybody) would not get its shared containers: one for each that it cannot have, none when
/// it can have them all. It changes nothing, wakes no container and starts no daemon. `home` is the doze home; a project's
/// own `home` has no part in it: there is one daemon for the shared containers of all of them.
#[must_use]
pub fn refusals(cfg: &Config, home: &Path, exe: PathBuf, version: &str) -> Vec<Refusal> {
    let hidden = Hidden::of(home, exe, version);
    let asks = match asks(cfg) {
        Ok(asks) => asks,
        Err(why) => return vec![unasked(why)],
    };
    asks.into_iter()
        .filter_map(|w| refusal(w.block, &w.ask, hidden.check(&w.ask, w.settings)))
        .collect()
}

/// Asks for every shared container of `cfg` with its settings as they are now, for every project that uses it. Those before
/// the one that is refused stay changed, so [`refusals`] is asked first. What is given back is said to the person: where one
/// stays although doze.hcl has another port.
///
/// # Errors
/// One cannot be had.
pub fn change(
    cfg: &Config,
    home: &Path,
    exe: PathBuf,
    version: &str,
) -> Result<Vec<String>, Refusal> {
    let hidden = Hidden::of(home, exe, version);
    let mut stays = Vec::new();
    for mut w in asks(cfg).map_err(unasked)? {
        let differs = hidden.check(&w.ask, w.settings);
        w.ask.change = true;
        let joined = hidden.join(&w.ask);
        if let (Ok(ShareAnswer::Differs(d, _)), Ok(ShareAnswer::Given(share))) = (&differs, &joined)
            && d.settings.iter().any(|s| s == "port")
        {
            stays.push(format!(
                "the shared container {} stays at {}, where {} was told it is; the port of doze.hcl counts once no other project uses it",
                w.ask.name,
                share.address,
                listed(&d.projects)
            ));
        }
        if let Some(refused) = refusal(w.block, &w.ask, joined) {
            return Err(refused);
        }
    }
    Ok(stays)
}

fn listed(all: &[ShareProject]) -> String {
    let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
    names.join(" and ")
}

/// Nothing could be asked.
fn unasked(why: String) -> Refusal {
    Refusal::NotAvailable {
        block: "doze.hcl".into(),
        why,
    }
}

fn refusal(block: String, ask: &ShareAsk, answer: Result<ShareAnswer, String>) -> Option<Refusal> {
    match answer {
        Ok(ShareAnswer::Given(_)) => None,
        Ok(ShareAnswer::Differs(differs, _)) => Some(Refusal::Differs {
            block,
            name: ask.name.clone(),
            differs,
            stack: ask.project.name.clone(),
        }),
        Err(why) => Some(Refusal::NotAvailable { block, why }),
    }
}
