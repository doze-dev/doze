//! Whether a stack can have the shared containers its doze.hcl asks for, as doze's daemon for them says. `doze up` asks before
//! it stops the daemon that runs the stack now: the new one asks the same as it reads doze.hcl.
//!
//! [`look`] changes nothing. [`change`] is for the settings of a container that other projects use too, once a person
//! agreed to change it for all of them, as they were shown it.

use crate::share::{Hidden, asks, in_words, unseen_in_words};
use doze_config::Config;
use doze_control::{DiffersView, ShareAnswer, ShareAsk, ShareDiffers, ShareProject, UnseenVolume};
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

/// What `cfg` would get of its shared containers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// One for each that it cannot have.
    pub refusals: Vec<Refusal>,
    /// A sentence for each that no other project uses, which is made again with these settings and starts without what is in
    /// a volume it has now, and how to have that back.
    pub without: Vec<String>,
}

/// Each shared container of `cfg` that its running stack, whose instances are `now`, was told another address of than it would
/// be told today: names were set up on this machine since, or taken away. In words; it changes nothing.
#[must_use]
pub fn moved(
    cfg: &Config,
    home: &Path,
    exe: PathBuf,
    version: &str,
    now: &[doze_control::InstanceView],
) -> Vec<String> {
    let hidden = Hidden::of(home, exe, version);
    asks(cfg)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|w| {
            let (was, ports) = told(now, &w.ask.name)?;
            match hidden.check(&w.ask, w.settings) {
                Ok(ShareAnswer::Given(share)) => another(&w.ask.name, &was, &share)
                    .or_else(|| another_port(&w.ask.name, ports, &share)),
                _ => None,
            }
        })
        .collect()
}

/// The address that a running stack was told of the shared container `name`, whatever it calls it itself, and its other ports.
fn told<'a>(
    now: &'a [doze_control::InstanceView],
    name: &str,
) -> Option<(String, &'a [doze_control::PortView])> {
    let view = now.iter().find(|v| v.shared == name)?;
    let at = [&view.shared_address, &view.address];
    let at = at.into_iter().find(|a| !a.is_empty()).cloned()?;
    Some((at, &view.ports))
}

/// That `name` is not reached at `was` any more; `None` when it is, or when it is not known (no daemon runs it).
fn another(name: &str, was: &str, now: &doze_control::ShareView) -> Option<String> {
    let at = match now.address.as_str() {
        "" if now.new_port => "a port on 127.0.0.1",
        "" => return None,
        at if at == was => return None,
        at => at,
    };
    Some(format!(
        "the shared container {name} is reached at {at} now, not at {was}"
    ))
}

/// The same of the first of its other ports (`were`) that is somewhere else. A stack may have a name of its own for the
/// container, so of two names only the numbers are compared.
fn another_port(
    name: &str,
    were: &[doze_control::PortView],
    now: &doze_control::ShareView,
) -> Option<String> {
    let place = |at: &str| {
        let (host, port) = doze_config::split_host_port(at)?;
        Some((doze_names::in_zone(&host), port))
    };
    were.iter().find_map(|p| {
        let at = now.ports.get(&p.name).filter(|at| !at.is_empty())?;
        let moved = !p.address.is_empty() && place(at) != place(&p.address);
        moved.then(|| {
            format!(
                "port {:?} of the shared container {name} is reached at {at} now, not at {}",
                p.name, p.address
            )
        })
    })
}

/// What `cfg` (read without asking anybody) would get of its shared containers. It changes nothing, wakes no
/// container and starts no daemon. `home` is the doze home; a project's own `home` has no part in it: there is one daemon for the shared containers of all of them.
#[must_use]
pub fn look(cfg: &Config, home: &Path, exe: PathBuf, version: &str) -> Look {
    let hidden = Hidden::of(home, exe, version);
    let mut look = Look::default();
    let asks = match asks(cfg) {
        Ok(asks) => asks,
        Err(why) => {
            look.refusals.push(unasked(why));
            return look;
        }
    };
    for w in asks {
        let answer = match w.unread {
            Some(why) => Err(why.to_owned()),
            None => hidden.check(&w.ask, w.settings),
        };
        if let Ok(ShareAnswer::Given(share)) = &answer {
            look.without.extend(without(&w.block, &share.unseen));
        }
        look.refusals.extend(refusal(w.block, &w.ask, answer));
    }
    look
}

fn without(block: &str, unseen: &[UnseenVolume]) -> Option<String> {
    let said = doze_config::unseen::without(block, &unseen_in_words(unseen));
    Some(said).filter(|s| !s.is_empty())
}

/// What a person agreed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Yes {
    /// Whatever it is: said by a script, with nothing shown.
    Whatever,
    /// What they were shown, and no more: not a project that came since, nor another setting or volume.
    To(Vec<DiffersView>),
}

impl Yes {
    /// Whether `d`, of the shared container `name`, is all of it agreed to.
    #[must_use]
    pub fn covers(&self, name: &str, d: &ShareDiffers) -> bool {
        match self {
            Yes::Whatever => true,
            Yes::To(shown) => shown.iter().any(|s| s.name == name && d.is_within(&s.why)),
        }
    }

    fn put_in(&self, ask: &mut ShareAsk) {
        let shown = match self {
            Yes::Whatever => None,
            Yes::To(all) => match all.iter().find(|s| s.name == ask.name) {
                Some(shown) => Some(shown.why.clone()),
                // Nothing was said of this one.
                None => return,
            },
        };
        (ask.change, ask.agreed) = (true, shown);
    }
}

/// What [`change`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// Those that others use and that are changed now.
    pub names: Vec<String>,
    /// Said to the person: where one stays although doze.hcl has another port.
    pub stays: Vec<String>,
    /// As [`Look::without`], of all that were changed.
    pub without: Vec<String>,
    /// The first that cannot be had: for more than was agreed to, or at all. Those after it were not asked for.
    pub refused: Option<Refusal>,
}

/// Asks for every shared container of `cfg` with its settings as they are now, for every project that uses it, as far as
/// `yes` goes. Those before the one that is refused stay changed, so [`look`] is asked first. It takes as long as their
/// images do to fetch.
pub fn change(cfg: &Config, home: &Path, exe: PathBuf, version: &str, yes: &Yes) -> Changed {
    let hidden = Hidden::of(home, exe, version);
    let mut did = Changed::default();
    let asks = match asks(cfg) {
        Ok(asks) => asks,
        Err(why) => {
            did.refused = Some(unasked(why));
            return did;
        }
    };
    for mut w in asks {
        if let Some(why) = w.unread {
            did.refused = refusal(w.block, &w.ask, Err(why.to_owned()));
            break;
        }
        let differs = hidden.check(&w.ask, w.settings);
        yes.put_in(&mut w.ask);
        let joined = hidden.join(&w.ask);
        if let (Ok(ShareAnswer::Differs(d, _)), Ok(ShareAnswer::Given(share))) = (&differs, &joined)
            && d.settings.iter().any(|s| s == "port")
        {
            did.stays.push(format!(
                "the shared container {} stays at {}, where {} was told it is; the port of doze.hcl counts once no other project uses it",
                w.ask.name,
                share.address,
                listed(&d.projects)
            ));
        }
        if matches!(joined, Ok(ShareAnswer::Given(_))) {
            match &differs {
                Ok(ShareAnswer::Differs(d, _)) => {
                    did.names.push(w.ask.name.clone());
                    did.without.extend(without(&w.block, &d.unseen));
                }
                Ok(ShareAnswer::Given(v)) => did.without.extend(without(&w.block, &v.unseen)),
                Err(_) => {}
            }
        }
        did.refused = refusal(w.block, &w.ask, joined);
        if did.refused.is_some() {
            break;
        }
    }
    did
}

/// What the change costs, in words.
#[must_use]
pub fn costs(d: &ShareDiffers) -> String {
    in_words(d).costs()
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

#[cfg(test)]
mod tests {
    use super::{another, another_port, told};
    use doze_control::{InstanceView, ShareView};

    /// One whose `env_file` cannot be read is not asked for: it would be made, for all projects, without its password.
    #[cfg(unix)]
    #[test]
    #[allow(clippy::unwrap_used)]
    fn one_whose_env_file_cannot_be_read_is_refused_before_anybody_is_asked() {
        use super::{Refusal, Yes, change, look};
        let dir = std::env::temp_dir().join(format!("dz-share-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bytes.env"), b"PASSWORD=\xff\n").unwrap();
        let hcl = "stack = \"shop\"\ncontainer \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n  env_file = \"bytes.env\"\n  shared = true\n}\n";
        let env = std::collections::BTreeMap::from([(
            "DOZE_HOME".to_owned(),
            dir.join("home").to_string_lossy().into_owned(),
        )]);
        let path = dir.join("doze.hcl").to_string_lossy().into_owned();
        let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
            doze_config::parse(hcl, &path, o, false)
        })
        .unwrap();
        let (home, exe) = (dir.join("home"), dir.join("no-such-doze"));
        let looked = look(&cfg, &home, exe.clone(), "dev").refusals;
        let changed = change(&cfg, &home, exe, "dev", &Yes::Whatever).refused;
        for refusal in looked.into_iter().map(Some).chain([changed]) {
            let Some(Refusal::NotAvailable { why, .. }) = refusal else {
                panic!("{refusal:?}");
            };
            assert!(
                why.contains("bytes.env cannot be read: it is not UTF-8"),
                "{why}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A stack that has a name of its own for it, one of an older doze or without a name, and one that was told nothing.
    #[test]
    fn a_stack_was_told_the_common_address_whatever_it_calls_the_container() {
        let common = "db.shared.doze:5432";
        for (address, shared_address, want) in [
            ("db.shop.doze:5432", common, Some(common)),
            (common, "", Some(common)),
            ("", "", None),
        ] {
            let view = InstanceView {
                shared: "db".into(),
                address: address.into(),
                shared_address: shared_address.into(),
                ..InstanceView::default()
            };
            let views = [view];
            let at = told(&views, "db").map(|(at, _)| at);
            assert_eq!(at.as_deref(), want);
        }
        assert!(told(&[], "db").is_none());
    }

    #[test]
    fn an_address_that_changed_is_said_in_both_directions_and_an_unknown_one_is_not() {
        let (name, port) = ("db.shared.doze:5432", "127.0.0.1:15432");
        let at = |address: &str, new_port| ShareView {
            address: address.into(),
            new_port,
            ..ShareView::default()
        };
        for (was, now, want) in [
            (name, at(name, false), None),
            (port, at(port, false), None),
            (name, at("", false), None),
            (name, at(port, false), Some((port, name))),
            (port, at(name, false), Some((name, port))),
            (name, at("", true), Some(("a port on 127.0.0.1", name))),
        ] {
            let want = want.map(|(at, was)| {
                format!("the shared container db is reached at {at} now, not at {was}")
            });
            assert_eq!(another("db", was, &now), want);
        }
    }

    /// The main port can be where it was while another one is not.
    #[test]
    fn a_further_port_that_moved_is_said() {
        let (own, common) = ("db.shop.doze:9000", "db.shared.doze:9000");
        for (was, now, said) in [
            (own, common, false),
            (common, "db.shared.doze:9001", true),
            ("127.0.0.1:9000", common, true),
            (common, "127.0.0.1:9000", true),
            (own, "", false),
        ] {
            let were = [doze_control::PortView {
                name: "web".into(),
                address: was.into(),
                ..doze_control::PortView::default()
            }];
            let share = ShareView {
                ports: [("web".to_owned(), now.to_owned())].into(),
                ..ShareView::default()
            };
            let want = format!(
                "port \"web\" of the shared container db is reached at {now} now, not at {was}"
            );
            assert_eq!(
                another_port("db", &were, &share),
                said.then_some(want),
                "{was} {now}"
            );
        }
    }
}
