//! How doze.hcl differs from what the running daemon read when it started: its blocks and stack-wide settings, by the
//! prints it left (`run/blocks.json`, `run/settings.prints`), the module builds that doze.lock pins (`run/modules.pins`),
//! and what tells an edit from another reading of the same file (`run/inputs.prints`). `doze up` restarts the daemon for
//! it, and `doze sync` says it.

mod env_files;
mod given;

use crate::diag::{Diagnostic, ids};
use crate::stack::Stack;
use doze_config::inputs::Edited;
use doze_control::{Build, Connection};
use doze_order::Order;

/// How doze.hcl's blocks differ from the ones the running daemon started with (Go `diffBlocks`).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Drift {
    /// Each block that differs, by name: its kind and how (`changed`, `new`, `removed`).
    changes: Vec<(String, doze_config::Kind, &'static str)>,
    /// What a changed module block, by name, makes that it did not when the daemon started (`bucket receipts`).
    makes: Vec<(String, String)>,
    /// Each block of which only the `url` differs, by name: its kind. The daemon takes it without a restart.
    urls: Vec<(String, doze_config::Kind)>,
    unchanged: usize,
    /// Each stack-wide setting that differs, by its name in doze.hcl (`defaults`, `tls`).
    settings: Vec<String>,
    /// Each module whose doze.lock pin moved since the daemon started: its source, the version it runs, the one pinned.
    pins: Vec<(String, String, String)>,
    /// The containers of doze.hcl that projects share.
    shared: Vec<String>,
    /// Each container whose `env_file` gives it other variables: its name, the file, and the variables' names.
    env_files: Vec<(String, String, String)>,
    /// Why its shared containers are reached elsewhere than it was told ([`Self::with_moved`]).
    moved: Vec<String>,
    /// It is the project's `.env` that was edited since, and doze.hcl was not.
    dotenv: bool,
    /// The variables that have another value than the daemon got.
    variables: Vec<String>,
    /// What of all this differs by the variables alone.
    given: given::Given,
    /// Those that a saved file of variables gives another value, beside an edit of doze.hcl.
    saved: Vec<String>,
    /// doze.hcl has the text that the daemon read: what differs is by the variables.
    same_text: bool,
    /// The daemon is another doze's, and its record cannot say what was edited: who started it, in words.
    another: Option<String>,
    /// The login item started it, so it has not what this terminal's environment has ([`Self::with_terminal`]).
    no_terminal: bool,
    /// Which blocks differ is not known: there is no record of them, or it is another doze's.
    unnamed: bool,
    since: Since,
}

/// Whether what the daemon read was edited since, by what it noted of that.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Since {
    #[default]
    Same,
    Edited,
    /// It noted nothing.
    Unknown,
}

impl Drift {
    /// The file now against the record of the daemon that answers on `conn`; nothing when there is no record to compare
    /// with.
    pub(crate) fn of(stack: &Stack, cfg: &doze_config::Config, conn: &Connection) -> Drift {
        use doze_daemon::started_pins;
        let run = stack.run_dir();
        let mut d = match doze_daemon::ctl::blocks(&run) {
            Some(then) => Drift::between(&then, &cfg.block_fingerprints()),
            None => Drift {
                unnamed: true,
                ..Drift::default()
            },
        };
        let shared = cfg.instances.iter().filter(|i| i.shared().is_some());
        d.shared = shared.map(|i| i.name.clone()).collect();
        if let Some(then) = doze_daemon::ctl::settings(&run) {
            d.settings = doze_config::changed_settings(&then, &cfg.setting_prints());
        }
        d.dotenv = dotenv_saved(stack, &run);
        if let Some(then) = started_pins::started(&run) {
            let declared = pinned_by(cfg, |_| true);
            d.pins = started_pins::moved(&then, &started_pins::in_lock(&stack.project.lock()));
            d.pins.retain(|(source, ..)| declared.contains(source));
        }
        let edited = doze_daemon::ctl::inputs(&run).map(|then| {
            let edited = Edited::between(&then, &cfg.inputs);
            d.given = given::Given::of(stack, cfg, &then, &edited);
            edited
        });
        let env_files = edited.as_ref().map(|e| e.env_files.clone());
        d.recorded_by((conn.daemon(), &crate::ctx::build()), edited)
            .with_env_files(cfg, env_files.unwrap_or_default())
    }

    /// With what the record of the doze that `said` who it is can tell. A print holds good within one build
    /// (`doze_config::fingerprint`): another one makes others of the same file, so what "changed" is no edit anybody made.
    /// The daemon still starts again, on this doze; which blocks are in the file is known by their names. Two builds from
    /// one developer's folder say the same of themselves, so what doze.hcl was read from decides (`edited`; `None`: it is
    /// not recorded): the same text and variables are no edit, and others are one, though the blocks cannot be named.
    fn recorded_by(
        mut self,
        (said, own): (Option<&Build>, &Build),
        edited: Option<Edited>,
    ) -> Drift {
        self.since = match &edited {
            None => Since::Unknown,
            Some(e) if e.is_none() => Since::Same,
            Some(_) => Since::Edited,
        };
        if self.since == Since::Same {
            self.urls.clear();
        }
        match edited.filter(|_| self.since == Since::Edited) {
            Some(e) => {
                self.same_text = !e.files;
                self.dotenv &= self.same_text;
                self.saved = self.given.saved(&e);
                self.variables = self.given.variables(e);
                if said == Some(own) {
                    return self;
                }
            }
            None => self.dotenv = false,
        }
        // Of these the machine has a say, and each is one plain value: another one is another one in every build.
        let machine = |s: &String| said == Some(own) && matches!(s.as_str(), "names" | "home");
        let edit = |(_, _, what): &(String, doze_config::Kind, &str)| *what == "changed";
        let had = self.changes.len() + self.settings.len();
        self.changes.retain(|c| !edit(c));
        self.settings.retain(machine);
        if had == self.changes.len() + self.settings.len() {
            return self;
        }
        self.unnamed = true;
        self.makes.clear();
        self.urls.clear();
        self.unchanged = 0;
        self.another = Some(match said.map(|b| b.version.as_str()) {
            None | Some("") => "an older doze started it".to_owned(),
            // The same by its own word: a developer's builds, or what doze is told of the machine (names, ports).
            _ if said == Some(own) => {
                "doze, or its set-up on this machine, changed since it started".to_owned()
            }
            Some(v) if v == own.version => "another build of doze started it".to_owned(),
            Some(v) => format!("doze {v} started it, and this is {}", own.version),
        });
        self
    }

    /// With each shared container that is reached elsewhere now, in words: its apps start again to be told.
    pub(crate) fn with_moved(self, moved: Vec<String>) -> Drift {
        Drift { moved, ..self }
    }

    /// With `no_terminal`: the daemon came back after a restart, nothing of it is awake, and a person is at a terminal.
    pub(crate) fn with_terminal(self, no_terminal: bool) -> Drift {
        Drift {
            no_terminal,
            ..self
        }
    }

    fn between(
        then: &std::collections::BTreeMap<String, doze_config::BlockPrint>,
        now: &std::collections::BTreeMap<String, doze_config::BlockPrint>,
    ) -> Drift {
        let mut d = Drift::default();
        for (name, n) in now {
            match then.get(name) {
                None => d.changes.push((name.clone(), n.kind, "new")),
                Some(t) if t.fingerprint != n.fingerprint => {
                    d.changes.push((name.clone(), n.kind, "changed"));
                    let new = n.makes.iter().filter(|m| !t.makes.contains(m));
                    d.makes.extend(new.map(|m| (name.clone(), m.clone())));
                }
                Some(t) if t.url != n.url => d.urls.push((name.clone(), n.kind)),
                Some(_) => d.unchanged += 1,
            }
        }
        for (name, t) in then.iter().filter(|(name, _)| !now.contains_key(*name)) {
            d.changes.push((name.clone(), t.kind, "removed"));
        }
        d.changes.order_by(|a, b| a.0.cmp(&b.0));
        d
    }

    /// Whether `name`'s own block is another one now, or gone, or gets other variables.
    pub(crate) fn is_changed(&self, name: &str) -> bool {
        self.changes.iter().any(|(n, ..)| n == name)
            || self.env_files.iter().any(|(n, ..)| n == name)
    }

    /// Why a running daemon must be restarted to read doze.hcl again, said in a line (`search is new in doze.hcl`);
    /// `None` when nothing that takes a restart differs ([`Self::urls`] does not).
    pub(crate) fn reason(&self) -> Option<String> {
        let all: Vec<String> = self.differs().into_iter().chain(self.terminal()).collect();
        (!all.is_empty()).then(|| all.join("; "))
    }

    /// That a person's own daemon is to take the place of the one that came back, as long as nothing is awake.
    pub(crate) fn terminal(&self) -> Option<String> {
        self.no_terminal.then(|| {
            "it came back after the restart, without the environment of this terminal".into()
        })
    }

    /// [`Self::reason`], for what the daemon runs with alone: it restarts for that whatever is awake.
    pub(crate) fn differs(&self) -> Option<String> {
        let all: Vec<String> = self.another.iter().cloned().chain(self.edits()).collect();
        (!all.is_empty()).then(|| all.join("; "))
    }

    /// What somebody changed that takes a restart, each in words.
    fn edits(&self) -> Vec<String> {
        let blocks = self.changes.iter().map(|(name, _, _)| name.as_str());
        let read: Vec<&str> = self
            .settings
            .iter()
            .map(String::as_str)
            .chain(blocks)
            .collect();
        let mut all: Vec<String> = Vec::new();
        match self.variables() {
            said if read.is_empty() => all.extend(self.unnamed_reason(said)),
            _ if self.dotenv => all.push(format!(".env changed ({})", read.join(", "))),
            Some((them, are)) if self.same_text => {
                all.push(format!(
                    "{them} {are} not what {} ({})",
                    was(are),
                    read.join(", ")
                ));
            }
            said => {
                all.extend(self.blocks_reason());
                let both = self.both_reason();
                let edited = self.settings.iter();
                let edited = edited.filter(|s| both.is_none() && !self.given.alone_sets(s));
                all.extend(edited.map(|s| setting_reason(s)));
                all.extend(both);
                all.extend(said.map(|(them, are)| self.by_value(&them, are)));
            }
        }
        let moved = |(source, then, now): &(String, String, String)| {
            format!("doze.lock moved {source} from {then} to {now}")
        };
        let env_file = |(name, file, variables): &(String, String, String)| {
            format!("{file} changed ({name}: {variables})")
        };
        all.extend(self.env_files.iter().map(env_file));
        all.extend(self.pins.iter().map(moved));
        all.extend(self.moved.iter().cloned());
        all
    }

    /// That somebody edited, when which blocks it is about is not known; `said`: [`Self::variables`].
    fn unnamed_reason(&self, said: Option<(String, &'static str)>) -> Option<String> {
        if !self.unnamed || self.since != Since::Edited {
            return None;
        }
        Some(match said {
            _ if self.dotenv => ".env changed since it started".to_owned(),
            Some((them, are)) if self.same_text => format!("{them} {are} not what {}", was(are)),
            _ => "doze.hcl was edited since it started".to_owned(),
        })
    }

    /// Whether anybody edited anything is not known, and so not whether the stack has what doze.hcl says.
    pub(crate) fn cannot_tell(&self) -> bool {
        self.unnamed && self.since == Since::Unknown
    }

    /// The variables that have another value (`the variable KEY`), and whether they are one.
    fn variables(&self) -> Option<(String, &'static str)> {
        match self.variables.as_slice() {
            [] => None,
            [one] => Some((format!("the variable {one}"), "is")),
            all => Some((format!("the variables {}", all.join(", ")), "are")),
        }
    }

    /// What of it is about the block `target` of `cfg`, and the whole stack; empty: all of it.
    pub(crate) fn about(mut self, cfg: &doze_config::Config, target: &str) -> Drift {
        if !target.is_empty() {
            let its = pinned_by(cfg, |i| i.name == target);
            self.pins.retain(|(source, ..)| its.contains(source));
            self.changes.retain(|(name, ..)| name == target);
            self.urls.retain(|(name, _)| name == target);
            self.makes.retain(|(name, _)| name == target);
            self.env_files.retain(|(name, ..)| name == target);
        }
        self
    }

    /// Why nothing is applied to the running daemon: it does not have what doze.hcl says now. `None`: it has, or only
    /// doze is another one.
    pub(crate) fn behind(&self) -> Option<Diagnostic> {
        let makes: Vec<&str> = self.makes.iter().map(|(_, made)| made.as_str()).collect();
        let not_yet = match makes.as_slice() {
            [] => None,
            [one] => Some(format!("{one} is not made yet")),
            [all @ .., last] => Some(format!("{} and {last} are not made yet", all.join(", "))),
        };
        let why = self.not_applied()?;
        let d = match not_yet {
            Some(what) => Diagnostic::new(ids::EDITED_SINCE, what).note(why),
            None => Diagnostic::new(
                ids::EDITED_SINCE,
                format!("{why}, and the running stack does not have that yet"),
            ),
        };
        Some(d.fix("doze up"))
    }

    /// What `doze up` would apply, in words; `None`: the daemon has what doze.hcl says.
    pub(crate) fn not_applied(&self) -> Option<String> {
        let edits = self.edits();
        match edits.is_empty() {
            true => self.urls_reason(),
            false => Some(edits.join("; ")),
        }
    }

    /// What the daemon reads that is another now, and whether it is one.
    fn edited(&self) -> (String, &'static str) {
        match self.variables() {
            Some(them) if self.same_text && !self.dotenv => them,
            _ => match self.both() {
                Some(both) => (both, "are"),
                None => (self.file().to_owned(), "is"),
            },
        }
    }

    /// The file that is read again for it.
    pub(crate) fn file(&self) -> &'static str {
        match self.dotenv {
            true => doze_config::dotenv::NAME,
            false => "doze.hcl",
        }
    }

    /// [`Self::urls`], and what changed them.
    pub(crate) fn urls_reason(&self) -> Option<String> {
        let by = match self.same_text && !self.dotenv || !self.saved.is_empty() {
            true => "with",
            false => "in",
        };
        Some(format!("{} changed {by} {}", self.urls()?, self.edited().0))
    }

    /// That `them` have another value, beside an edit of doze.hcl, with what differs by that alone.
    fn by_value(&self, them: &str, are: &str) -> String {
        let settings = self.settings.iter().filter(|s| self.given.alone_sets(s));
        let blocks = self.changes.iter().map(|(name, ..)| name);
        let blocks = blocks.filter(|name| self.given.alone(name));
        let what: Vec<&str> = settings.chain(blocks).map(String::as_str).collect();
        let why = format!("{them} {are} not what {}", was(are));
        match what.is_empty() {
            true => why,
            false => format!("{why} ({})", what.join(", ")),
        }
    }

    /// The blocks' part of [`Self::reason`], when doze.hcl was edited.
    fn blocks_reason(&self) -> Option<String> {
        let word = |what: &str| match what {
            "new" => "is new in doze.hcl",
            "removed" => "was taken out of doze.hcl",
            _ => "changed in doze.hcl",
        };
        let edited = self.changes.iter();
        // What a file of variables may have changed is said beside it ([`Self::both_reason`]).
        let its = |what: &str| self.saved.is_empty() || what != "changed";
        let edited = edited.filter(|(n, _, what)| its(what) && !self.given.alone(n));
        let edited: Vec<_> = edited.collect();
        match edited.as_slice() {
            [] => None,
            [(name, _, what)] => Some(format!("{name} {}", word(what))),
            all => Some(format!(
                "doze.hcl changed since it started ({})",
                all.iter()
                    .map(|(n, _, w)| format!("{n} {w}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// Whose `url` alone changed, said as a person would (`db's url`, `the urls of cache, db`); `None` when no block's
    /// did.
    pub(crate) fn urls(&self) -> Option<String> {
        match self.urls.as_slice() {
            [] => None,
            [(name, _)] => Some(format!("{name}'s url")),
            all => {
                let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
                Some(format!("the urls of {}", names.join(", ")))
            }
        }
    }

    /// Go's section: nothing when nothing differs.
    pub(crate) fn human(&self, p: crate::paint::Paint) -> String {
        let another = self.another.as_ref().map(|another| {
            let up = p.cmd("doze up");
            format!("{another}: {up} restarts the stack on this one (data is kept)\n\n")
        });
        another.unwrap_or_default() + &self.edits_human(p)
    }

    /// What was edited since the daemon started, block by block.
    fn edits_human(&self, p: crate::paint::Paint) -> String {
        use doze_config::Kind;
        if self.changes.is_empty() && self.urls.is_empty() && self.settings.is_empty() {
            return self.env_files_human(p) + &self.pins_human(p);
        }
        let (what, are) = self.edited();
        let differ = if are == "are" { "differ" } else { "differs" };
        let mut out = format!("{what} {differ} from what the running daemon started with:\n\n");
        for name in &self.settings {
            out.push_str(&format!(
                "  {} {name:<14} {:<9} {:<8} {}\n",
                p.warn("~"),
                "stack",
                "changed",
                p.dim("the whole stack restarts with it")
            ));
        }
        for (name, kind, what) in &self.changes {
            let (sym, effect) = match (*what, kind) {
                ("new", _) if self.shared.contains(name) => (
                    p.ok("+"),
                    "shared with other projects; starts when something uses it",
                ),
                (_, Kind::Container) if self.shared.contains(name) => (
                    p.warn("~"),
                    "shared with other projects; doze up says what happens to its data",
                ),
                ("new", _) => (p.ok("+"), "starts when something uses it"),
                ("removed", _) => (p.fail("-"), "stops; its data is kept"),
                (_, Kind::Module) => (p.warn("~"), "restarts, and its structure is re-applied"),
                (_, Kind::Task) => (p.warn("~"), "runs again if its inputs changed"),
                _ => (p.warn("~"), "restarts"),
            };
            out.push_str(&format!(
                "  {sym} {name:<14} {:<9} {what:<8} {}\n",
                kind.as_str(),
                p.dim(effect)
            ));
            for (_, made) in self.makes.iter().filter(|(of, _)| of == name) {
                out.push_str(&format!("      {} {made}\n", p.ok("+")));
            }
        }
        for (name, kind) in &self.urls {
            out.push_str(&format!(
                "  {} {name:<14} {:<9} {:<8} {}\n",
                p.warn("~"),
                kind.as_str(),
                "changed",
                p.dim("its url alone: said anew, and it is not restarted for it")
            ));
        }
        if self.unchanged > 0 {
            let s = if self.unchanged == 1 { "" } else { "s" };
            out.push_str(&format!("\n  {} block{s} unchanged\n", self.unchanged));
        }
        let starts = format!("  the daemon reads {what} when it starts: ");
        let (when, does) = match self.changes.is_empty() && self.settings.is_empty() {
            true => ("  ", " has the daemon read it again (nothing restarts)"),
            false => (starts.as_str(), " restarts it to apply this (data is kept)"),
        };
        out.push_str(&format!(
            "\n{}{}{}\n\n",
            p.dim(when),
            p.cmd("doze up"),
            p.dim(does)
        ));
        out.push_str(&self.env_files_human(p));
        out.push_str(&self.pins_human(p));
        out
    }

    /// The modules doze.lock pins other than the running daemon's: nothing when none moved.
    fn pins_human(&self, p: crate::paint::Paint) -> String {
        if self.pins.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "doze.lock pins other module builds than the running daemon started with:\n\n",
        );
        for (source, then, now) in &self.pins {
            out.push_str(&format!(
                "  {} {source:<14} {then} → {now}  {}\n",
                p.warn("~"),
                p.dim("its services restart on it")
            ));
        }
        out.push_str(&format!(
            "\n{}{}{}\n\n",
            p.dim("  the daemon reads doze.lock when it starts: "),
            p.cmd("doze up"),
            p.dim(" restarts it to apply this (data is kept)")
        ));
        out
    }
}

/// Why a setting that differs takes a restart. Names are turned on by the machine's set-up as well as in doze.hcl.
fn setting_reason(name: &str) -> String {
    match name {
        "names" => ".doze names were turned on or off".to_owned(),
        name => format!("{name} changed in doze.hcl"),
    }
}

/// What it was, said beside `is` or `are`.
fn was(are: &str) -> &'static str {
    match are {
        "are" => "they were when it started",
        _ => "it was when it started",
    }
}

/// The sources of the modules `cfg` uses.
pub(crate) fn module_sources(cfg: &doze_config::Config) -> Vec<String> {
    pinned_by(cfg, |_| true)
}

/// The modules, as doze.lock names them, that the blocks of `cfg` that `of` picks run. A pin that no block has stays in
/// doze.lock, and nothing runs it.
fn pinned_by(
    cfg: &doze_config::Config,
    of: impl Fn(&doze_config::Instance) -> bool,
) -> Vec<String> {
    let modules = cfg
        .instances
        .iter()
        .filter(|i| i.kind() == doze_config::Kind::Module && of(i));
    let source = |i: &doze_config::Instance| doze_fetch::registry::source::Source::parse(&i.ty);
    modules.filter_map(source).map(|s| s.to_string()).collect()
}

/// Whether the project's `.env` was saved after the daemon whose folder is `run` read it: by their times, as the app
/// tells it.
fn dotenv_saved(stack: &Stack, run: &doze_daemon::ctl::RunDir) -> bool {
    let saved = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let dotenv = stack
        .project
        .config
        .with_file_name(doze_config::dotenv::NAME);
    saved(&dotenv) > saved(&run.blocks_file())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use doze_config::{BlockPrint, Kind};
    use std::collections::BTreeMap;

    /// Whether `name`'s block differs from the one the daemon started with.
    fn differs(d: &Drift, name: &str) -> bool {
        d.changes.iter().any(|(n, _, _)| n == name)
    }

    /// A doze.hcl whose `cloud` is a module, and `web` is not.
    fn modules() -> doze_config::Config {
        let block = |name: &str, ty: &str, kind| doze_config::Instance {
            name: name.into(),
            ty: ty.into(),
            kind: Some(kind),
            ..Default::default()
        };
        doze_config::Config {
            instances: vec![
                block("cloud", "aws", Kind::Module),
                block("web", "app", Kind::App),
            ],
            ..Default::default()
        }
    }

    fn print(kind: Kind, fp: &str) -> BlockPrint {
        BlockPrint {
            kind,
            ty: String::new(),
            fingerprint: fp.into(),
            url: String::new(),
            makes: Vec::new(),
        }
    }

    /// Every state: nothing edited is up to date, and nothing else is.
    #[test]
    fn what_was_edited_is_never_up_to_date() {
        let module = |fp: &str, makes: &[&str]| BlockPrint {
            makes: makes.iter().map(|m| (*m).to_owned()).collect(),
            ..print(Kind::Module, fp)
        };
        let then: BTreeMap<_, _> = [("aws".to_owned(), module("1", &["bucket a"]))].into();
        let said = |now: BlockPrint, target: &str| {
            let now = [("aws".to_owned(), now)].into();
            let d = Drift::between(&then, &now)
                .about(&modules(), target)
                .behind()?;
            assert_eq!(
                (d.id, d.fix.as_deref()),
                (ids::EDITED_SINCE, Some("doze up"))
            );
            Some(d.message)
        };
        assert_eq!(said(module("1", &["bucket a"]), ""), None);
        let more = module("2", &["bucket a", "bucket b", "queue c"]);
        for target in ["", "aws"] {
            assert_eq!(
                said(more.clone(), target).as_deref(),
                Some("bucket b and queue c are not made yet")
            );
        }
        assert_eq!(said(more, "web"), None, "another block's edit");
        assert_eq!(
            said(module("2", &["bucket a", "bucket b"]), "").as_deref(),
            Some("bucket b is not made yet")
        );
        assert_eq!(
            said(module("2", &[]), "").as_deref(),
            Some("aws changed in doze.hcl, and the running stack does not have that yet")
        );
        let url = BlockPrint {
            url: "new".into(),
            ..module("1", &["bucket a"])
        };
        assert_eq!(
            said(url, "").as_deref(),
            Some("aws's url changed in doze.hcl, and the running stack does not have that yet")
        );
    }

    /// A `url` edit is said, and is no reason to restart; beside one that is, the restart takes both.
    #[test]
    fn a_url_alone_is_no_reason_to_restart() {
        let at = |fp: &str, url: &str| BlockPrint {
            url: url.into(),
            ..print(Kind::Container, fp)
        };
        let then: BTreeMap<_, _> = [("db".to_owned(), at("1", "a"))].into();
        let now: BTreeMap<_, _> = [("db".to_owned(), at("1", "b"))].into();
        let d = Drift::between(&then, &now);
        assert_eq!((d.reason(), d.urls().as_deref()), (None, Some("db's url")));
        assert!(!differs(&d, "db"));
        assert_eq!(
            d.human(crate::paint::Paint::new(false)),
            "doze.hcl differs from what the running daemon started with:\n\n  \
             ~ db             container changed  its url alone: said anew, and it is not restarted for it\n\n  \
             doze up has the daemon read it again (nothing restarts)\n\n"
        );
        let now: BTreeMap<_, _> = [("db".to_owned(), at("2", "b"))].into();
        let d = Drift::between(&then, &now);
        assert_eq!(d.reason().as_deref(), Some("db changed in doze.hcl"));
        assert_eq!(d.urls(), None);
        let two = [
            ("cache".to_owned(), at("1", "a")),
            ("db".to_owned(), at("1", "a")),
        ];
        let now = two.clone().map(|(n, p)| {
            (
                n,
                BlockPrint {
                    url: String::new(),
                    ..p
                },
            )
        });
        let d = Drift::between(&two.into(), &now.into());
        assert_eq!(d.urls().as_deref(), Some("the urls of cache, db"));
    }

    /// A stack-wide setting is a reason to restart whatever the blocks say, and is said by its name.
    #[test]
    fn a_stack_wide_setting_that_changed_is_a_reason_to_restart() {
        let d = Drift {
            settings: vec!["defaults".into()],
            urls: vec![("db".into(), Kind::Container)],
            ..Drift::default()
        };
        assert_eq!(d.reason().as_deref(), Some("defaults changed in doze.hcl"));
        let env = Drift {
            dotenv: true,
            changes: vec![("db".into(), Kind::Container, "changed")],
            settings: vec!["defaults".into()],
            ..Drift::default()
        };
        assert_eq!(env.reason().as_deref(), Some(".env changed (defaults, db)"));
        let said = env.human(crate::paint::Paint::new(false));
        assert!(
            said.starts_with(".env differs from what")
                && said.contains("the daemon reads .env when it starts"),
            "{said}"
        );
        let text = d.human(crate::paint::Paint::new(false));
        assert!(
            text.contains("~ defaults       stack     changed  the whole stack restarts with it\n")
                && text.contains("doze up restarts it to apply this"),
            "{text}"
        );
    }

    /// Go's suite (`TestSyncNamesTheBlocksThatDifferFromTheRunningDaemon`): a changed, a new and a removed block, one
    /// unchanged, and how to apply them.
    #[test]
    fn the_blocks_that_differ_are_named_with_what_applying_them_does() {
        let then: BTreeMap<_, _> = [
            ("api".to_owned(), print(Kind::App, "1")),
            ("old".to_owned(), print(Kind::App, "2")),
            ("same".to_owned(), print(Kind::App, "3")),
        ]
        .into();
        let now: BTreeMap<_, _> = [
            ("api".to_owned(), print(Kind::App, "9")),
            ("mail".to_owned(), print(Kind::Service, "4")),
            ("same".to_owned(), print(Kind::App, "3")),
        ]
        .into();
        let d = Drift::between(&then, &now);
        assert!(
            differs(&d, "api") && differs(&d, "mail") && differs(&d, "old") && !differs(&d, "same")
        );
        let text = d.human(crate::paint::Paint::new(false));
        assert_eq!(
            text,
            "doze.hcl differs from what the running daemon started with:\n\n  \
             ~ api            app       changed  restarts\n  \
             + mail           service   new      starts when something uses it\n  \
             - old            app       removed  stops; its data is kept\n\n  \
             1 block unchanged\n\n  \
             the daemon reads doze.hcl when it starts: doze up restarts it to apply this (data is kept)\n\n"
        );
        assert_eq!(
            Drift::between(&then, &then).human(crate::paint::Paint::new(false)),
            ""
        );
    }

    /// Nothing of a shared container runs here, and what becomes of its data is `doze up`'s to say.
    #[test]
    fn a_shared_container_is_said_to_be_one() {
        let d = Drift {
            changes: vec![
                ("cache".into(), Kind::Container, "new"),
                ("db".into(), Kind::Container, "changed"),
                ("old".into(), Kind::Container, "removed"),
            ],
            shared: vec!["cache".into(), "db".into()],
            ..Drift::default()
        };
        let said = d.human(crate::paint::Paint::new(false));
        for line in [
            "+ cache          container new      shared with other projects; starts when something uses it",
            "~ db             container changed  shared with other projects; doze up says what happens to its data",
            "- old            container removed  stops; its data is kept",
        ] {
            assert!(said.contains(line), "{said}");
        }
        assert!(said.contains("doze up restarts it to apply this"), "{said}");
    }

    /// A daemon that another doze started made its prints its own way: no edit is claimed that nobody made. It starts again
    /// all the same, and a block that is new or gone is still said.
    #[test]
    fn what_another_doze_recorded_is_not_taken_for_an_edit() {
        let build = |version: &str, commit: &str| Build {
            version: version.into(),
            protocol: 2,
            commit: commit.into(),
        };
        let own = build("v0.5.0", "b");
        let drift = |also: Option<(String, Kind, &'static str)>| Drift {
            changes: [("db".to_owned(), Kind::Container, "changed")]
                .into_iter()
                .chain(also)
                .collect(),
            settings: vec!["defaults".into()],
            unchanged: 3,
            ..Drift::default()
        };
        let by = |said: Option<&Build>, files: bool| {
            let edited = Edited {
                files,
                ..Edited::default()
            };
            drift(None).recorded_by((said, &own), Some(edited))
        };
        for (said, why) in [
            (
                Some(build("v0.4.0", "a")),
                "doze v0.4.0 started it, and this is v0.5.0",
            ),
            (
                Some(build("v0.5.0", "a")),
                "another build of doze started it",
            ),
            (Some(build("", "")), "an older doze started it"),
            (None, "an older doze started it"),
        ] {
            let human = format!("{why}: doze up restarts the stack on this one (data is kept)\n\n");
            let d = by(said.as_ref(), false);
            assert_eq!(d.reason().as_deref(), Some(why));
            assert!(d.behind().is_none(), "nobody edited anything: {why}");
            assert!(!d.cannot_tell());
            assert_eq!(d.human(crate::paint::Paint::new(false)), human);
            // A real edit is one under every build, for the stack and for each block: which it is about is not known.
            for target in ["", "web"] {
                let d = by(said.as_ref(), true).about(&modules(), target);
                let edited = "doze.hcl was edited since it started";
                assert_eq!(d.reason(), Some(format!("{why}; {edited}")));
                let behind = d.behind().unwrap();
                assert_eq!(behind.id, ids::EDITED_SINCE);
                assert!(behind.message.starts_with(edited), "{}", behind.message);
                assert_eq!(d.human(crate::paint::Paint::new(false)), human);
            }
            // Without a note of what it read, neither is claimed.
            let d = drift(None).recorded_by((said.as_ref(), &own), None);
            assert!(d.behind().is_none() && d.cannot_tell(), "{why}");
        }
        let d = by(Some(&own), true);
        assert_eq!(
            d.reason().as_deref(),
            Some("db changed in doze.hcl; defaults changed in doze.hcl"),
            "its own record is believed"
        );
        assert!(d.behind().is_some());
        let old = build("v0.4.0", "a");
        let new = drift(Some(("mail".into(), Kind::Service, "new")));
        let d = new.recorded_by((Some(&old), &own), None);
        assert!(d.behind().unwrap().message.starts_with("mail is new in"));
        assert_eq!(
            d.reason().as_deref(),
            Some("doze v0.4.0 started it, and this is v0.5.0; mail is new in doze.hcl")
        );
        assert!(d.human(crate::paint::Paint::new(false)).contains("+ mail"));
    }

    /// Nothing differs: nothing to restart for, whoever started it.
    #[test]
    fn a_stack_that_has_it_all_is_not_restarted_for_another_doze() {
        let build = |version: &str| Build {
            version: version.into(),
            protocol: 2,
            commit: "a".into(),
        };
        let builds = (Some(&build("v0.4.0")), &build("v0.5.0"));
        let same = Drift::default().recorded_by(builds, None);
        assert_eq!(same.reason(), None);
        assert!(!same.cannot_tell(), "every print is what it was");
    }

    /// What of a variable is said when the blocks cannot be named, and with no record of the blocks at all.
    #[test]
    fn an_edit_whose_blocks_are_not_known_is_said() {
        let build = |commit: &str| Build {
            version: "v0.5.0".into(),
            protocol: 2,
            commit: commit.into(),
        };
        let (own, other) = (build("b"), build("a"));
        let key = Edited {
            files: false,
            variables: vec!["KEY".into()],
            ..Edited::default()
        };
        let changed = |dotenv: bool| Drift {
            changes: vec![("db".into(), Kind::Container, "changed")],
            dotenv,
            ..Drift::default()
        };
        for (dotenv, why) in [
            (false, "the variable KEY is not what it was when it started"),
            (true, ".env changed since it started"),
        ] {
            let d = changed(dotenv).recorded_by((Some(&other), &own), Some(key.clone()));
            let said = d.behind().unwrap().message;
            assert!(said.starts_with(why), "{said}");
        }
        let none = || Drift {
            unnamed: true,
            ..Drift::default()
        };
        let d = none().recorded_by((Some(&own), &own), Some(key));
        assert!(d.behind().is_some() && d.reason().is_some());
        let d = none().recorded_by((Some(&own), &own), None);
        assert!(d.behind().is_none() && d.cannot_tell());
    }

    /// Two builds from one folder call themselves the same, so what was read decides whether somebody edited: the text and
    /// the variables, or that it is not known. `names` is the machine's too. Each: what was read, what of it is said, and
    /// whether sync goes on.
    #[test]
    fn what_was_read_tells_an_edit_from_another_build_of_the_same_name() {
        let own = Build {
            version: "dev".into(),
            protocol: 2,
            commit: String::new(),
        };
        let edited = |files: bool, variables: &[&str]| {
            let variables = variables.iter().map(|v| (*v).to_owned()).collect();
            Some(Edited {
                files,
                variables,
                ..Edited::default()
            })
        };
        let build = "doze, or its set-up on this machine, changed since it started";
        let key = "the variable KEY is not what it was when it started (db)";
        let keys = "the variables A, B are not what they were when it started (db)";
        let file = "db changed in doze.hcl";
        let both = "db changed in doze.hcl; the variable KEY is not what it was when it started";
        let row = |read, dotenv: bool, setting: &str, said: &str, goes_on: bool| {
            let settings = Some(setting).filter(|s| !s.is_empty()).into_iter();
            let d = Drift {
                changes: vec![("db".into(), Kind::Container, "changed")],
                urls: vec![("cache".into(), Kind::Container)],
                settings: settings.map(str::to_owned).collect(),
                dotenv,
                ..Drift::default()
            };
            let d = d.recorded_by((Some(&own), &own), read);
            assert_eq!(d.reason().as_deref(), Some(said));
            assert_eq!(d.behind().is_none(), goes_on, "{said}");
            d.human(crate::paint::Paint::new(false))
        };
        row(edited(false, &[]), false, "", build, true);
        row(edited(false, &[]), true, "defaults", build, true);
        row(None, false, "", build, true);
        row(edited(true, &[]), true, "", file, false);
        row(edited(true, &["KEY"]), true, "", both, false);
        row(
            edited(false, &["KEY"]),
            true,
            "",
            ".env changed (db)",
            false,
        );
        let said = row(edited(false, &["KEY"]), false, "", key, false);
        assert!(!said.contains("doze.hcl differs"), "{said}");
        assert!(said.starts_with("the variable KEY differs from"), "{said}");
        let said = row(edited(false, &["A", "B"]), false, "", keys, false);
        assert!(said.starts_with("the variables A, B differ from"), "{said}");
        let names = format!("{build}; .doze names were turned on or off");
        row(edited(false, &[]), false, "names", &names, false);
    }

    /// A pin is its module's: said to who asks for the whole stack or for a block that it runs, and to nobody else.
    #[test]
    fn a_pin_is_about_the_blocks_of_its_module() {
        let moved = |target: &str| {
            let d = Drift {
                pins: vec![("doze/aws".into(), "0.3.10".into(), "0.3.11".into())],
                ..Drift::default()
            };
            d.about(&modules(), target).behind().is_some()
        };
        assert_eq!(
            (moved(""), moved("cloud"), moved("web")),
            (true, true, false)
        );
        assert_eq!(pinned_by(&modules(), |_| true), ["doze/aws"]);
    }

    #[test]
    fn a_module_pin_moved_in_the_lock_is_a_reason_to_restart_and_is_said() {
        let mut d = Drift {
            pins: vec![("doze/aws".into(), "0.3.10".into(), "0.3.11".into())],
            ..Drift::default()
        };
        assert_eq!(
            d.reason().as_deref(),
            Some("doze.lock moved doze/aws from 0.3.10 to 0.3.11")
        );
        assert_eq!(
            d.human(crate::paint::Paint::new(false)),
            "doze.lock pins other module builds than the running daemon started with:\n\n  \
             ~ doze/aws       0.3.10 → 0.3.11  its services restart on it\n\n  \
             the daemon reads doze.lock when it starts: doze up restarts it to apply this (data is kept)\n\n"
        );
        d.changes.push(("search".into(), Kind::Container, "new"));
        assert_eq!(
            d.reason().as_deref(),
            Some("search is new in doze.hcl; doze.lock moved doze/aws from 0.3.10 to 0.3.11")
        );
        assert!(!differs(&d, "cloud"), "a block's own drift is its block's");
    }
}
