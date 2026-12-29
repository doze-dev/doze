//! What an uninstall does with what was found, as data and in the order it is done: what goes, what stays, what is
//! somebody else's to remove. `--dry-run`, the question and the run read the same one.

use super::daemons::same;
use super::found::{Found, Names, engine_stays, size, taken};
use super::programs::{APP, Program, Remover};
use super::{backups, files};
use doze_containers_cli::leaving as engine;
use doze_names::setup::{shell_quote as quote, trust::untold_words};
use doze_order::Order;
use doze_os::fs::shown;
use serde::Serialize;
use std::path::{Path, PathBuf};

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
    /// The volumes that go and no project made: all of them, where a row names the first.
    #[serde(skip)]
    pub(super) volumes: Option<Vec<String>>,
}

impl Steps {
    /// Something that is not doze's and came while the steps were done.
    pub(super) fn came(&mut self, at: &Path) {
        self.stay(
            unknown_is(at),
            format!("{} ({})", shown(at), taken(at)),
            true,
        );
    }

    pub(crate) fn has(&self, step: Step) -> bool {
        self.goes.iter().any(|g| g.step == step)
    }

    /// What goes here and not in `shown`, for a person. What runs is compared by itself (`Found::started_since`), and the
    /// home's files one by one when they go.
    pub(super) fn not_in(&self, shown: &Steps) -> Vec<String> {
        let new = |g: &&Goes| {
            let by_what = match g.step {
                Step::QuitApp | Step::Projects | Step::Files => return false,
                Step::Data if !g.what.ends_with(IMAGES) => return false,
                // How much it is, and how much of it is awake, may differ.
                Step::Data | Step::Engine => true,
                _ => false,
            };
            let is = |s: &Goes| {
                (s.step, &s.what) == (g.step, &g.what) && (by_what || s.detail == g.detail)
            };
            !shown.goes.iter().any(is)
        };
        let rows = self.goes.iter().filter(new).map(|g| g.what.clone());
        // Where nobody could tell them it was said that there may be some. Who was shown them all was not told of others.
        let untold = shown.volumes.is_some() && self.goes.iter().any(|g| g.what == UNTOLD_VOLUMES);
        let rows = rows.chain(untold.then(|| "volumes that can no longer be listed".to_owned()));
        let volumes = self.volumes.iter().zip(&shown.volumes);
        let volumes = volumes.flat_map(|(now, then)| now.iter().filter(|v| !then.contains(v)));
        rows.chain(volumes.map(|v| format!("the volume {v}")))
            .collect()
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
    projects(f, home, &mut s);
    engine(f, &mut s);
    names(f, home, &mut s);
    if let Some(l) = &f.link {
        s.add(
            Step::Link,
            "the link on your PATH",
            format!("{} → {}", shown(&l.at), shown(&l.to)),
        );
    }
    if let Some(l) = &f.login.app {
        s.add(Step::Login, "the start at login", shown(l));
    }
    for item in &f.login.after_restart {
        s.add(
            Step::Login,
            "what brings projects back after a restart",
            shown(item.file()),
        );
    }
    files(f, home, delete_data, &mut s);
    data(f, home, delete_data, &mut s);
    kept(f, home, &mut s);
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
        let at = word(&shown(at));
        s.by_hand.push(format!(
            "DOZE_HOME={at} doze uninstall   (another doze home; before this one)"
        ));
    }
    for fp in &f.old_roots {
        s.by_hand.push(format!(
            "sudo security delete-certificate -t -Z {fp} /Library/Keychains/System.keychain   (an older doze certificate, still trusted)"
        ));
    }
    if let Some(why) = &f.unread {
        s.by_hand.push(format!(
            "look for other doze homes, and for older doze certificates in Keychain Access   ({why})"
        ));
    }
    for u in &f.unplaced {
        s.by_hand.push(format!("{}, before this: {}", u.fix, u.who));
    }
    if !f.own {
        s.stay("the app and the program", OWN, false);
    }
    s.goes.order_by_key(|g| g.step);
    s
}

/// `text` as one word of a command that a person pastes: in quotes where a shell would read more in it.
fn word(text: &str) -> String {
    let safe = |c: char| c.is_alphanumeric() || "/._-+@".contains(c);
    match !text.is_empty() && text.chars().all(safe) {
        true => text.to_owned(),
        false => quote(text),
    }
}

fn projects(f: &Found, home: &Path, s: &mut Steps) {
    let (shared, own): (Vec<_>, Vec<_>) = f.stacks.iter().partition(|p| p.shared);
    let names: Vec<String> = own.iter().map(|p| p.said()).collect();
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
    for p in shared {
        let of = p
            .home
            .as_ref()
            .map(|home| format!(" (of the doze home {})", shown(home)));
        s.add(
            Step::Projects,
            format!("the containers they share{}", of.unwrap_or_default()),
            "stopped after them",
        );
    }
    for p in &f.stacks {
        if let Some(at) = p.outside(home) {
            let whose = match &p.home {
                Some(home) => format!("of the doze home {}", shown(home)),
                None => "its doze.hcl keeps it there".to_owned(),
            };
            let what = if p.shared {
                "shared containers' data".to_owned()
            } else {
                format!("{}'s data", p.name)
            };
            s.stay(
                what,
                format!("{} ({}; {whose})", shown(at), taken(at)),
                false,
            );
        }
    }
}

fn engine(f: &Found, s: &mut Steps) {
    let Some(e) = &f.engine.engine else {
        return docker(f, s);
    };
    if let Some(why) = e.kept_for() {
        s.stay("the container engine", why, false);
        if e.script.is_some() {
            s.add(
                Step::Engine,
                "your use of the container engine",
                "you leave the doze-containers group",
            );
        }
        docker_beside(f, e.still_yours, s);
        return;
    }
    docker(f, s);
    if !e.installed {
        return;
    }
    let detail = match e.awake.len() {
        // One that sleeps is not woken to be asked.
        0 if !e.asked => "with what runs in it".to_owned(),
        0 => String::new(),
        1 => "1 container is awake, and stops".to_owned(),
        n => format!("{n} containers are awake, and stop"),
    };
    s.add(Step::Engine, "the container engine", detail);
    if let Some(p) = &e.stuck {
        let fix = p.fix.clone().unwrap_or_default();
        s.by_hand.push(format!("{fix}, before this: {}", p.message));
    }
}

/// Docker's side of an engine that stays. The place it has in Docker is the whole computer's, so it stays with it; the
/// context is this person's, and goes unless a program of theirs still uses the engine.
fn docker_beside(f: &Found, still_yours: bool, s: &mut Steps) {
    if let Some(d) = &f.engine.socket {
        s.stay(
            "doze as Docker's default",
            format!("{} leads to the engine that stays", d.path),
            false,
        );
        let back = match &d.was {
            Some(was) => format!("sudo ln -sfn {} {}", quote(was), quote(&d.path)),
            None => format!("sudo rm {}", quote(&d.path)),
        };
        s.by_hand
            .push(format!("{back}   (when Docker is not to use it any more)"));
    }
    if !still_yours {
        context(f, s);
    } else if f.engine.context.is_some() || f.engine.context_old.is_some() {
        s.stay(
            "the Docker context",
            "named doze; it is the engine's that stays",
            false,
        );
    }
}

fn docker(f: &Found, s: &mut Steps) {
    if let Some(d) = &f.engine.socket {
        let back = match &d.was {
            Some(was) => format!("{} leads to {was} again", d.path),
            None => format!("{} goes, as nothing was there before", d.path),
        };
        s.add(Step::Socket, "doze as Docker's default", back);
    }
    if let Some((at, to)) = &f.engine.socket_doubt {
        s.by_hand.push(format!(
            "look at {at}: it leads to {to}, and doze has a note that it made it, which cannot be right"
        ));
    }
    context(f, s);
}

fn context(f: &Found, s: &mut Steps) {
    // One that docker uses would leave it pointing at nothing: it stays until docker uses another.
    let (unset, sets) = match f.engine.context_in_shell {
        true => (
            "unset DOCKER_CONTEXT; ",
            "; if a start-up file sets DOCKER_CONTEXT, take it out",
        ),
        false => ("", ""),
    };
    let away = format!("{unset}docker context use default && docker context rm doze");
    let used = f.engine.context_in_use;
    if let Some(config) = f.engine.context_untold.as_ref() {
        let why = format!(
            "named doze; whether docker uses it cannot be told, as {} cannot be read",
            shown(config)
        );
        s.stay("a Docker context", why, false);
        s.by_hand
            .push(format!("{away}   (once {} is put right)", shown(config)));
    } else if f.engine.context.is_some() {
        if used {
            s.stay(
                "the Docker context",
                "named doze; docker uses it now",
                false,
            );
            s.by_hand
                .push(format!("{away}   (docker uses the doze context now{sets})"));
        } else {
            s.add(Step::Context, "the Docker context", "named doze");
        }
    } else if f.engine.context_old.is_some() {
        s.stay(
            "a Docker context",
            "named doze; it leads to another place than this engine",
            false,
        );
        let command = if used {
            &away
        } else {
            "docker context rm doze"
        };
        s.by_hand
            .push(format!("{command}   (it has an old address{sets})"));
    }
}

fn names(f: &Found, home: &Path, s: &mut Steps) {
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
    let files = matches!(f.names, Names::Kept(_)) && files::has_names(home);
    if !f.users.is_empty() && (f.machine.setup.remains() || files) {
        let who = f.users.join(", ");
        s.stay("the .doze names", format!("used by {who}"), false);
    }
}

/// Doze's own files, each entry of the home by its name.
fn files(f: &Found, home: &Path, delete_data: bool, s: &mut Steps) {
    let mut go: Vec<&PathBuf> = f.files.made.iter().collect();
    if delete_data {
        go.extend(&f.files.with_projects);
    }
    if !go.is_empty() {
        let what = if f.files.disks.is_empty() && (f.files.no_data() || delete_data) {
            "doze's folder"
        } else {
            "doze's own files"
        };
        let names: Vec<String> = go
            .iter()
            .map(|p| {
                let name = shown(p.strip_prefix(home).unwrap_or(p));
                match std::fs::read_link(p) {
                    Ok(to) => format!("{name} (a link; {} stays)", shown(&to)),
                    Err(_) => name,
                }
            })
            .collect();
        s.add(
            Step::Files,
            what,
            format!("{}: {}", shown(home), names.join(", ")),
        );
    } else if !f.mixed && home.is_dir() && !files::has_files(home) {
        s.add(Step::Files, "doze's folder", shown(home));
    }
}

/// The data in the home, and the engine's where that is not in it.
fn data(f: &Found, home: &Path, delete_data: bool, s: &mut Steps) {
    let elsewhere = f.files.elsewhere(home);
    let mut all: Vec<(&str, &PathBuf)> = Vec::new();
    all.extend(f.files.projects.iter().map(|at| (PROJECTS, at)));
    all.extend(f.files.engine.iter().map(|at| (IMAGES, at)));
    shelf(f, home, &elsewhere, delete_data, s);
    unread(f, delete_data, s);
    disks(f, s);
    own_folders(f, home, s);
    let (few, many) = unknown(f, home);
    for (at, all) in many {
        let folders = all.iter().any(|p| p.is_dir());
        let kind = if folders {
            "files and folders"
        } else {
            "files"
        };
        let bytes = all
            .iter()
            .map(|p| files::size(p))
            .fold(0, u64::saturating_add);
        let (what, detail) = (
            format!("{} {kind} doze does not know", all.len()),
            format!("in {} ({})", shown(&at), size(bytes)),
        );
        if delete_data && f.own {
            s.add(Step::Data, what, detail);
        } else {
            s.stay(what, detail, f.own);
        }
    }
    // Of a folder somebody named as doze's home, what is not doze's is never doze's to delete.
    if f.own {
        all.extend(few.into_iter().map(|at| (unknown_is(at), at)));
    } else {
        for at in few {
            s.stay(
                unknown_is(at),
                format!("{} ({})", shown(at), taken(at)),
                false,
            );
        }
    }
    for (what, at) in all {
        let leads = elsewhere.iter().find(|(link, _)| link == at);
        one(what, at, leads.map(|(_, to)| to), delete_data, s);
    }
    if delete_data {
        for (link, to) in elsewhere.iter().take(MOST_LINKS) {
            let detail = format!("{} ({}; {} leads there)", shown(to), taken(to), shown(link));
            s.stay("data outside doze's folder", detail, false);
        }
        if elsewhere.len() > MOST_LINKS {
            let more = elsewhere.len() - MOST_LINKS;
            s.stay("data outside doze's folder", format!("{more} more"), false);
        }
    }
    if let Some(at) = &f.engine_data {
        engine_data(f, at, delete_data, s);
    }
    if delete_data
        && s.goes
            .iter()
            .any(|g| g.step == Step::Data && g.what == IMAGES)
    {
        foreign(f, s);
    }
}

/// The volumes that no project made and that go with the engine's data: a person may not think of them.
fn foreign(f: &Found, s: &mut Steps) {
    let Some(all) = &f.engine.foreign else {
        let why = "the engine could not be asked; those that docker or compose made go too";
        return s.add(Step::Data, UNTOLD_VOLUMES, why);
    };
    let mut names = all
        .iter()
        .take(MOST_VOLUMES)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if all.len() > MOST_VOLUMES {
        names.push_str(&format!(" and {} more", all.len() - MOST_VOLUMES));
    }
    match all.len() {
        0 => {}
        1 => s.add(Step::Data, "1 volume that no doze project made", names),
        n => s.add(
            Step::Data,
            format!("{n} volumes that no doze project made"),
            names,
        ),
    }
    s.volumes = Some(all.clone());
}

/// What stays for the disk that is mounted in it.
fn disks(f: &Found, s: &mut Steps) {
    for (at, disk) in &f.files.disks {
        let (what, why) = match at == disk {
            true => ("a mounted disk", "nothing on it is touched".to_owned()),
            false => (
                "a folder with a disk in it",
                format!("a disk is mounted at {}, so all of it stays", shown(disk)),
            ),
        };
        s.stay(what, format!("{}: {why}", shown(at)), false);
    }
}

/// The projects' own folders in the home. One that runs is said already.
fn own_folders(f: &Found, home: &Path, s: &mut Steps) {
    let said = |at: &Path| {
        let mut of = f.stacks.iter().filter_map(|p| p.outside(home));
        of.any(|dir| same(dir, at))
    };
    for at in f.files.own.iter().filter(|at| !said(at)) {
        let detail = format!("{} ({})", shown(at), taken(at));
        let what = match at.is_dir() {
            true => "a project's own folder",
            false => "a project's own file",
        };
        s.stay(what, detail, false);
    }
}

/// One entry of the data at `at`; `leads`: the folder outside the home that it is a link to.
fn one(what: &str, at: &Path, leads: Option<&PathBuf>, delete_data: bool, s: &mut Steps) {
    match (leads, delete_data) {
        // One that leads nowhere, or to a place in the home.
        (None, _) if files::is_link(at) => {
            let to = std::fs::read_link(at).unwrap_or_default();
            let detail = format!("{} → {}", shown(at), shown(&to));
            match delete_data {
                true => s.add(Step::Data, what, detail),
                false => s.stay(what, detail, true),
            }
        }
        (None, true) => s.add(Step::Data, what, format!("{} ({})", shown(at), taken(at))),
        (None, false) => s.stay(what, format!("{} ({})", shown(at), taken(at)), true),
        // A link goes as a link.
        (Some(_), true) => s.add(
            Step::Data,
            match what == LINK {
                true => LINK.to_owned(),
                false => format!("the link to {what}"),
            },
            format!("{}; what it leads to stays", shown(at)),
        ),
        (Some(to), false) => s.stay(
            what,
            format!("{} ({}, in {})", shown(at), taken(at), shown(to)),
            true,
        ),
    }
}

/// The backups, on a line of their own: one may be all that is left of its data.
fn shelf(
    f: &Found,
    home: &Path,
    elsewhere: &[(PathBuf, PathBuf)],
    delete_data: bool,
    s: &mut Steps,
) {
    let all = &f.files.backups;
    let of_one = all
        .iter()
        .all(|b| Some(&b.stack) == all.first().map(|b| &b.stack));
    let Some(one) = all.first() else {
        return;
    };
    let top = home.join(backups::FOLDER);
    let at = one.at.parent().filter(|_| of_one).unwrap_or(&top);
    let bytes = all.iter().map(|b| b.bytes).fold(0, u64::saturating_add);
    let detail = format!("{}: {} ({})", backups::counted(all), shown(at), size(bytes));
    let what = match all.len() {
        1 => "1 backup".to_owned(),
        n => format!("{n} backups"),
    };
    let leads = elsewhere.iter().find(|(link, _)| *link == top);
    match (leads, delete_data) {
        (None, true) => s.add(
            Step::Data,
            what,
            format!("{detail}; a backup may be the only copy of its data"),
        ),
        (None, false) => s.stay(what, detail, true),
        (Some(_), true) => s.add(
            Step::Data,
            "the link to your backups",
            format!("{}; what it leads to stays", shown(&top)),
        ),
        (Some((_, to)), false) => s.stay(what, format!("{detail}, in {}", shown(to)), true),
    }
}

/// The backups that this doze cannot read: each may be all that is left of its data.
fn unread(f: &Found, delete_data: bool, s: &mut Steps) {
    for (at, why) in &f.files.unread {
        let what = "a backup doze cannot read";
        let detail = format!(
            "{} ({}): it {why}; it may be the only copy of its data",
            shown(at),
            taken(at)
        );
        if delete_data && f.own {
            s.add(Step::Data, what, detail);
        } else {
            s.stay(what, detail, f.own);
        }
    }
}

/// What else is not shown to be doze's: each by its name, and an entry of the home with many of them in it as one.
fn unknown<'a>(f: &'a Found, home: &Path) -> (Vec<&'a PathBuf>, Vec<(PathBuf, Vec<&'a PathBuf>)>) {
    let entry = |at: &Path| {
        let entry = at.strip_prefix(home).ok().and_then(|rel| rel.iter().next());
        entry.map_or_else(|| at.to_path_buf(), |entry| home.join(entry))
    };
    let (mut few, mut many) = (Vec::new(), Vec::new());
    // Those of one entry are beside each other.
    let unread = |p: &&PathBuf| f.files.unread.iter().any(|(at, _)| at == *p);
    let all: Vec<&PathBuf> = f.files.unknown.iter().filter(|p| !unread(p)).collect();
    for all in all.chunk_by(|a, b| entry(a) == entry(b)) {
        match all.first() {
            Some(first) if all.len() > MOST_FILES => many.push((entry(first), all.to_vec())),
            _ => few.extend(all),
        }
    }
    (few, many)
}

/// What is not shown to be doze's, for a person.
fn unknown_is(at: &Path) -> &'static str {
    match std::fs::symlink_metadata(at) {
        Ok(m) if m.is_dir() => "a folder doze does not know",
        Ok(m) if m.is_symlink() => LINK,
        _ => "a file doze does not know",
    }
}

/// Whether the engine's data outside the home is root's to delete now: asked for, on Linux, and nobody else's.
pub(crate) fn engine_data_goes(f: &Found, delete_data: bool) -> bool {
    let engine = f.engine.engine.as_ref();
    engine_data_waits(f, delete_data) && !engine.is_some_and(|e| e.stuck.is_some())
}

/// Whether the engine's data outside the home was asked for, is one person's, and is there still. The projects' records say
/// whose the volumes in it are, so they wait for it.
pub(crate) fn engine_data_waits(f: &Found, delete_data: bool) -> bool {
    let theirs = |e: &engine::Engine| !e.volumes_of.is_empty();
    let stays = f.engine.engine.as_ref().is_some_and(theirs) || engine_stays(&f.engine);
    delete_data && f.engine_data.is_some() && !stays && !cfg!(target_os = "macos")
}

/// The engine's data outside the home: root's on Linux, where a person told it to be on a Mac.
fn engine_data(f: &Found, at: &Path, delete_data: bool, s: &mut Steps) {
    let engine = f.engine.engine.as_ref();
    if let Some(why) = engine.and_then(engine::Engine::kept_for) {
        s.stay(IMAGES, format!("{}, {why}", shown(at)), false);
        return;
    }
    let theirs = engine.map(|e| e.volumes_of.join(", "));
    if let Some(theirs) = theirs.filter(|t| !t.is_empty()) {
        let why = format!("volumes of {theirs}, no project of this doze home, are in it");
        s.stay(IMAGES, format!("{}: {why}", shown(at)), false);
        let command = format!("sudo rm -rf {}", quote(&at.display().to_string()));
        s.by_hand
            .push(format!("{command}   (once nobody needs those volumes)"));
        return;
    }
    if cfg!(target_os = "macos") {
        let detail = format!(
            "{} ({}; DOZE_CONTAINERS_DATA put it there, so it is yours to delete)",
            shown(at),
            taken(at)
        );
        s.stay(IMAGES, detail, false);
        return;
    }
    let bytes = engine.and_then(|e| e.bytes);
    let size = bytes.map(|b| doze_display::size(i64::try_from(b).unwrap_or(i64::MAX)));
    // The engine keeps it as root.
    let size = size.map_or_else(|| ROOTS.to_owned(), |s| format!("{s}; {ROOTS}"));
    let detail = format!("{} ({size})", shown(at));
    // Root's script deletes the link, and never what it leads to.
    let to = files::is_link(at)
        .then(|| std::fs::canonicalize(at).ok())
        .flatten();
    if engine_data_goes(f, delete_data) {
        if let Some(to) = to {
            let what = format!("{}; what it leads to stays", shown(at));
            s.add(Step::Data, format!("the link to {IMAGES}"), what);
            let there = format!("{} ({size}; {} led there)", shown(&to), shown(at));
            s.stay(IMAGES, there, false);
        } else {
            s.add(Step::Data, IMAGES, detail);
        }
    } else {
        s.stay(IMAGES, detail, true);
    }
}

/// What stays because it is not shown to be doze's.
fn kept(f: &Found, home: &Path, s: &mut Steps) {
    if let Some(why) = &f.doubt {
        s.stay(
            format!("the folder {}", shown(home)),
            format!("all of it: {why}"),
            false,
        );
        s.by_hand.push(format!(
            "delete {}, once you have seen that nothing in it is yours",
            shown(home)
        ));
    }
    if f.homes_stay() {
        let at = shown(&home.join(files::HOMES));
        s.stay("the list of your doze homes", at, false);
    }
    if let Some(dir) = &f.untold {
        s.stay("doze's certificate", shown(dir), false);
        s.by_hand.push(untold_words(dir));
    }
    if files::is_link(home)
        && let Ok(to) = std::fs::canonicalize(home)
    {
        let detail = format!("{}: the folder it leads to", shown(&to));
        s.stay(format!("{} is a link", shown(home)), detail, false);
    }
    for at in &f.other_apps {
        s.stay(
            "another Doze.app",
            format!("{}: it is not doze's", shown(at)),
            false,
        );
    }
}

/// How many files doze does not know are said one by one in an entry of the home.
const MOST_FILES: usize = 20;
/// How many volumes are named.
const MOST_VOLUMES: usize = 10;
/// How many links that lead out of the home are said one by one.
const MOST_LINKS: usize = 5;
const PROJECTS: &str = "your projects' data";
const LINK: &str = "a link doze does not know";
/// Said when the home is a `DOZE_HOME` of its own.
const OWN: &str = "they go with your own ~/.doze; this is another doze home";
/// Beside the size of a folder only root may delete.
const ROOTS: &str = "root's, so it takes sudo";
const IMAGES: &str = "images, volumes and containers";
/// The row of the volumes that nobody can list.
const UNTOLD_VOLUMES: &str = "volumes of no doze project, if there are any";

/// The app or the program `p`, as something that goes.
pub(crate) fn program(f: &Found, p: &Program) -> Goes {
    let mut detail = shown(&p.at);
    // Not in the person's own Applications.
    let every =
        p.at.parent()
            .is_some_and(|d| f.all_users.as_deref() == Some(d));
    if p.what == APP && every {
        detail.push_str(" (every user of this Mac has it)");
    }
    Goes {
        step: match p.what == APP {
            true => Step::App,
            false => Step::Program,
        },
        what: p.what.into(),
        detail,
    }
}

fn programs(f: &Found, s: &mut Steps) {
    for p in &f.programs {
        match &p.by {
            Remover::Doze => s.goes.push(program(f, p)),
            Remover::Command(c) => s
                .by_hand
                .push(format!("{c}   ({}, {})", p.what, shown(&p.at))),
            Remover::Hand(h) => s.by_hand.push(h.clone()),
        }
    }
}
