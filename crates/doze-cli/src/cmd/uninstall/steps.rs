//! What an uninstall does with what was found, as data and in the order it is done: what goes, what stays, what is
//! somebody else's to remove. `--dry-run`, the question and the run read the same one.

use super::found::{Found, Names, taken};
use super::programs::Remover;
use doze_os::fs::shown;
use serde::Serialize;
use std::path::Path;

/// One step, in the order they are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Step {
    QuitApp,
    Projects,
    Socket,
    Engine,
    Names,
    Link,
    Context,
    Login,
    Files,
    Data,
    App,
    Program,
}

/// Something that goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Goes {
    pub(crate) step: Step,
    pub(crate) what: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) detail: String,
}

/// Something that stays, and how it is removed after all when a command does it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Stays {
    pub(crate) what: String,
    pub(crate) detail: String,
    /// Whether it is data that `--delete-data` takes.
    pub(crate) data: bool,
}

/// The whole of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Steps {
    pub(crate) goes: Vec<Goes>,
    pub(crate) stays: Vec<Stays>,
    /// What the person does, with another tool or by hand.
    pub(crate) by_hand: Vec<String>,
}

impl Steps {
    pub(crate) fn has(&self, step: Step) -> bool {
        self.goes.iter().any(|g| g.step == step)
    }

    fn add(&mut self, step: Step, what: impl Into<String>, detail: impl Into<String>) {
        self.goes.push(Goes {
            step,
            what: what.into(),
            detail: detail.into(),
        });
    }

    fn stay(&mut self, what: impl Into<String>, detail: impl Into<String>, data: bool) {
        self.stays.push(Stays {
            what: what.into(),
            detail: detail.into(),
            data,
        });
    }
}

/// What goes and what stays of `f`, in the doze home `home`.
pub(crate) fn steps(f: &Found, home: &Path, delete_data: bool) -> Steps {
    let mut s = Steps::default();
    if f.app_open {
        s.add(Step::QuitApp, "the Doze app is open", "it is asked to quit");
    }
    projects(f, &mut s);
    engine(f, &mut s);
    names(f, &mut s);
    if let Some(l) = &f.link {
        s.add(
            Step::Link,
            "the link on your PATH",
            format!("{} → {}", shown(&l.at), shown(&l.to)),
        );
    }
    if let Some(l) = &f.login {
        s.add(Step::Login, "the start at login", shown(l));
    }
    files(f, home, delete_data, &mut s);
    programs(f, &mut s);
    if f.mixed {
        s.by_hand.push(format!(
            "delete doze's files from {}: it holds your own files too, so doze leaves it alone",
            shown(home)
        ));
    }
    if let Some(l) = &f.other_link {
        s.by_hand.push(format!(
            "sudo rm {}   (it leads to another doze, {})",
            shown(&l.at),
            shown(&l.to)
        ));
    }
    for at in &f.shells {
        s.by_hand
            .push(format!("take the lines that run doze out of {}", shown(at)));
    }
    for at in &f.homes {
        let at = shown(at);
        s.by_hand.push(format!(
            "DOZE_HOME={at} doze uninstall   (another doze home; before this one)"
        ));
    }
    if !f.own {
        s.stay("the app and the program", OWN, false);
    }
    s.goes.sort_by_key(|g| g.step);
    s
}

fn projects(f: &Found, s: &mut Steps) {
    let (shared, own): (Vec<_>, Vec<_>) = f.stacks.iter().partition(|p| p.shared);
    let names: Vec<&str> = own.iter().map(|p| p.name.as_str()).collect();
    if let [one] = names.as_slice() {
        s.add(
            Step::Projects,
            "1 running project",
            format!("{one}: taken down first"),
        );
    } else if !names.is_empty() {
        s.add(
            Step::Projects,
            format!("{} running projects", names.len()),
            format!("{}: taken down first", names.join(", ")),
        );
    }
    if !shared.is_empty() {
        s.add(
            Step::Projects,
            "the containers they share",
            "stopped after them",
        );
    }
}

fn engine(f: &Found, s: &mut Steps) {
    let Some(e) = &f.engine.engine else {
        return docker(f, s);
    };
    if !e.others.is_empty() {
        let who = e.others.join(", ");
        s.stay("the container engine", format!("{who} uses it too"), false);
        return;
    }
    docker(f, s);
    if !e.installed {
        return;
    }
    let detail = match e.awake.len() {
        0 => String::new(),
        1 => "1 container is awake, and stops".to_owned(),
        n => format!("{n} containers are awake, and stop"),
    };
    s.add(Step::Engine, "the container engine", detail);
}

fn docker(f: &Found, s: &mut Steps) {
    if let Some(d) = &f.engine.socket {
        let back = match &d.was {
            Some(was) => format!("{} leads to {was} again", d.path),
            None => format!("{} goes, as nothing was there before", d.path),
        };
        s.add(Step::Socket, "doze as Docker's default", back);
    }
    if f.engine.context.is_some() {
        s.add(Step::Context, "the Docker context", "named doze");
        if f.engine.context_in_use {
            s.by_hand
                .push("docker context use default   (docker uses the doze context now)".to_owned());
        }
    }
}

fn names(f: &Found, s: &mut Steps) {
    match &f.names {
        Names::Nothing => {}
        Names::All => s.add(
            Step::Names,
            "the .doze names",
            "the helpers, the look-ups and the trust in doze's certificate",
        ),
        Names::Home => s.add(
            Step::Names,
            "your own domains",
            "their look-ups, and the trust in this home's certificate",
        ),
        Names::Kept(_) => {}
    }
    if !f.users.is_empty() && f.machine.setup.remains() {
        let who = f.users.join(", ");
        s.stay("the .doze names", format!("used by {who}"), false);
    }
}

fn files(f: &Found, home: &Path, delete_data: bool, s: &mut Steps) {
    let nothing_else = f.files.no_data() || delete_data;
    if !f.files.made.is_empty() {
        let what = if nothing_else {
            "doze's folder"
        } else {
            "doze's own files"
        };
        s.add(
            Step::Files,
            what,
            format!("{}: modules, logs, settings, certificates", shown(home)),
        );
    }
    let mut data: Vec<(&str, &std::path::PathBuf, String)> = Vec::new();
    if let Some(at) = &f.files.projects {
        data.push(("your projects' data", at, taken(at)));
    }
    if let Some(at) = &f.files.engine {
        data.push((IMAGES, at, taken(at)));
    }
    if let Some(at) = &f.engine_data {
        let bytes = f.engine.engine.as_ref().and_then(|e| e.bytes);
        let size = bytes.map(|b| doze_display::size(i64::try_from(b).unwrap_or(i64::MAX)));
        // The engine keeps it as root.
        let size = size.map_or_else(|| ROOTS.to_owned(), |s| format!("{s}; {ROOTS}"));
        data.push((IMAGES, at, size));
    }
    for at in &f.files.unknown {
        data.push(("a file doze does not know", at, taken(at)));
    }
    for (what, at, size) in data {
        let detail = match size.as_str() {
            "" => shown(at),
            size => format!("{} ({size})", shown(at)),
        };
        // A folder somebody named as the home may have anything in it.
        let unknown = !f.own && f.files.unknown.contains(at);
        if delete_data && !unknown {
            s.add(Step::Data, what, detail);
        } else {
            s.stay(what, detail, !unknown);
        }
    }
    if delete_data && !f.mixed && f.files.made.is_empty() && f.files.no_data() && home.is_dir() {
        s.add(Step::Files, "doze's folder", shown(home));
    }
}

/// Said when the home is a `DOZE_HOME` of its own.
const OWN: &str = "they go with your own ~/.doze; this is another doze home";
/// Beside the size of a folder only root may delete.
const ROOTS: &str = "root's, so it takes sudo";
const IMAGES: &str = "images, volumes and containers";

fn programs(f: &Found, s: &mut Steps) {
    for p in &f.programs {
        let step = if p.what == super::programs::APP {
            Step::App
        } else {
            Step::Program
        };
        match &p.by {
            Remover::Doze => s.add(step, p.what, shown(&p.at)),
            Remover::Command(c) => s
                .by_hand
                .push(format!("{c}   ({}, {})", p.what, shown(&p.at))),
            Remover::Hand(h) => s.by_hand.push(h.clone()),
        }
    }
}
