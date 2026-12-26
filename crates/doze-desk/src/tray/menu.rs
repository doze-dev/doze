//! The whole menu as data: what needs you, the favourites, what else is running, the containers' line, and the app's
//! own lines. A stack's submenu holds the few things done to a whole stack; a service, its logs, a restart and the
//! check for updates are in the app.

use super::{Line, Model, Needs, STOPPED, needs_of, shown};
use crate::StackKey;
use crate::attention::{Attention, Fix, Item};
use crate::favourites::{Favourite, Place, page_of_stack, place};
use crate::view::StackView;

/// What a line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    /// Open doze: the window, as it was.
    OpenDoze,
    /// Search or do… ⌘K: the window with ⌘K open.
    Palette,
    /// Settings… ⌘,.
    Settings,
    /// Quit doze ⌘Q; the stacks keep running.
    Quit,
    /// All stacks…: the window, on the list of them.
    Stacks,
    /// Open a folder…: the window, asking for one.
    Folder,
    /// The window, on a stack.
    OpenStack(StackKey),
    /// The window, on a service of a running stack.
    Instance(StackKey, String),
    /// A web address, in the browser.
    OpenUrl(String),
    /// A stack's action.
    Stack(StackKey, StackCmd),
    /// A Needs you item's fix, pressed from the menu.
    Fix(Box<(Item, Fix)>),
    /// The page that explains a Needs you item.
    Show(Box<Item>),
    /// Needs you, in the window.
    Bell,
    /// The window, on Containers.
    Containers,
}

/// A stack's action from its submenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackCmd {
    SleepAll,
    Down,
    /// Up, with what was up last time.
    Up,
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A command, with its key equivalent (`","` is ⌘,; empty for none).
    Item {
        cmd: Cmd,
        title: String,
        key: String,
    },
    /// A line with no command, dimmed.
    Note(String),
    /// A dimmed line whose words change by the second (a countdown): left out of the [`signature`], so it does not
    /// rebuild the menu every second, maybe while it is open.
    Detail(String),
    /// A section header ("Running", "Needs you · 2").
    Header(String),
    Separator,
    Submenu {
        title: String,
        entries: Vec<Entry>,
    },
}

/// What the menu is made from, besides the [`Model`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Bar<'a> {
    /// The bell's list.
    pub needs: Option<&'a Attention>,
    /// The stacks the model was built from.
    pub stacks: &'a [StackView],
    pub favourites: &'a [Favourite],
    /// How many containers outside every stack there are, and how many of them run (`containers::tray::outside`).
    pub containers: (usize, usize),
}

fn item(cmd: Cmd, title: impl Into<String>) -> Entry {
    keyed(cmd, title, "")
}

fn keyed(cmd: Cmd, title: impl Into<String>, key: &str) -> Entry {
    Entry::Item {
        cmd,
        title: title.into(),
        key: key.to_owned(),
    }
}

/// What a line does, said after its words where pressing it leaves the menu bar for somewhere.
fn then(title: &str, does: &str) -> String {
    format!("{title}   ·   {does}")
}

const OPENS_DOZE: &str = "opens doze";
const OPENS_PAGE: &str = "opens the page";

/// The menu.
#[must_use]
pub fn menu(m: &Model, bar: &Bar<'_>) -> Vec<Entry> {
    let needs = bar.needs.map(needs_of).unwrap_or_default();
    let mut out = Vec::new();
    for section in [
        needs_entries(&needs),
        favourites(m, bar),
        running(m, bar),
        containers(bar),
    ] {
        if !section.is_empty() {
            out.extend(section);
            out.push(Entry::Separator);
        }
    }
    out.push(item(Cmd::OpenDoze, "Open doze"));
    out.push(keyed(Cmd::Palette, "Search or do…", "k"));
    out.push(keyed(Cmd::Settings, "Settings…", ","));
    out.push(keyed(
        Cmd::Quit,
        then("Quit doze", "stacks keep running"),
        "q",
    ));
    out
}

/// Each red item a submenu with its detail, its fix and Show; the last line opens the bell for the rest.
fn needs_entries(n: &Needs) -> Vec<Entry> {
    let mut out = Vec::new();
    if !n.header.is_empty() {
        out.push(Entry::Header(n.header.clone()));
    }
    for l in &n.lines {
        let mut sub = Vec::new();
        if !l.detail.is_empty() {
            sub.push(Entry::Detail(l.detail.clone()));
            sub.push(Entry::Separator);
        }
        if let Some(f) = &l.fix {
            sub.push(item(
                Cmd::Fix(Box::new((l.item.clone(), f.clone()))),
                f.label.clone(),
            ));
        }
        sub.push(item(Cmd::Show(Box::new(l.item.clone())), "Show in doze"));
        out.push(Entry::Submenu {
            title: format!("⚠︎  {}", l.title),
            entries: sub,
        });
    }
    if !n.rest.is_empty() {
        out.push(item(Cmd::Bell, then(&n.rest, OPENS_DOZE)));
    }
    out
}

/// The favourites in the order they were starred. One that is gone is left out: the app's Settings names it.
fn favourites(m: &Model, bar: &Bar<'_>) -> Vec<Entry> {
    let mut out = Vec::new();
    for f in bar.favourites.iter().take(crate::favourites::MOST) {
        let name = || f.name(bar.stacks);
        let entry = match place(f, bar.stacks) {
            Place::Gone(_) => None,
            Place::Stack(st) => m
                .lines
                .iter()
                .find(|l| l.key == st.key)
                .map(|l| stack_entry(l, Some(st))),
            Place::Page { url, trouble, .. } => {
                let mut title = format!("{}{}", mark(trouble.is_some(), true), name());
                if let Some(word) = trouble {
                    title = then(&title, word);
                }
                Some(item(Cmd::OpenUrl(url), then(&title, OPENS_PAGE)))
            }
            // A stopped stack has no services to show: its own page says it is down, and has Up.
            Place::Shut(st) => Some(item(
                if st.instance(&f.service).is_some() {
                    Cmd::Instance(st.key.clone(), f.service.clone())
                } else {
                    Cmd::OpenStack(st.key.clone())
                },
                then(&format!("{}{}", mark(false, false), name()), OPENS_DOZE),
            )),
        };
        out.extend(entry);
    }
    if !out.is_empty() {
        out.insert(0, Entry::Header("Favourites".into()));
    }
    out
}

/// The running stacks that are no favourite, then the way to every stack, with how many are not listed.
fn running(m: &Model, bar: &Bar<'_>) -> Vec<Entry> {
    if m.lines.is_empty() {
        return vec![
            Entry::Note("No stacks yet".into()),
            item(Cmd::Folder, "Open a folder…"),
        ];
    }
    let starred = |l: &Line| {
        bar.favourites
            .iter()
            .any(|f| f.service.is_empty() && StackKey::new(&f.key) == l.key)
    };
    let (up, down): (Vec<&Line>, Vec<&Line>) = m
        .lines
        .iter()
        .filter(|l| !starred(l))
        .partition(|l| l.running);
    let listed = shown(&up);
    let mut out = Vec::new();
    if !listed.is_empty() {
        out.push(Entry::Header("Running".into()));
    } else if !m.lines.iter().any(|l| l.running) {
        out.push(Entry::Note("Nothing is running".into()));
    }
    let find = |k: &StackKey| bar.stacks.iter().find(|s| &s.key == k);
    out.extend(listed.iter().map(|l| stack_entry(l, find(&l.key))));
    let mut rest = Vec::new();
    if up.len() > listed.len() {
        rest.push(format!("{} more running", up.len() - listed.len()));
    }
    if !down.is_empty() {
        rest.push(format!("{} {STOPPED}", down.len()));
    }
    let title = if rest.is_empty() {
        "All stacks…".to_owned()
    } else {
        then("All stacks…", &rest.join(", "))
    };
    out.push(item(Cmd::Stacks, then(&title, OPENS_DOZE)));
    out
}

fn containers(bar: &Bar<'_>) -> Vec<Entry> {
    let title = match bar.containers {
        (0, _) => return Vec::new(),
        (_, 0) => "Containers · none running".to_owned(),
        (_, n) => format!("Containers · {n} running"),
    };
    vec![item(Cmd::Containers, then(&title, OPENS_DOZE))]
}

/// The mark before a line. It only repeats what the line says in words, for a menu that draws text alone.
fn mark(trouble: bool, on: bool) -> &'static str {
    if trouble {
        "⚠︎  "
    } else if on {
        "●  "
    } else {
        "○  "
    }
}

/// One stack's line and its submenu.
fn stack_entry(l: &Line, st: Option<&StackView>) -> Entry {
    let mut title = format!("{}{}", mark(l.trouble, l.running), l.name);
    if !l.sub.is_empty() {
        title = then(&title, &l.sub);
    }
    let k = &l.key;
    let act = |c, title: &str| item(Cmd::Stack(k.clone(), c), title);
    let mut entries = vec![item(Cmd::OpenStack(k.clone()), "Open in doze")];
    if l.running {
        if let Some(url) = st.and_then(page_of_stack) {
            entries.push(item(Cmd::OpenUrl(url), "Open its page"));
        }
        entries.push(Entry::Separator);
        if !st.is_some_and(StackView::all_asleep) {
            entries.push(act(StackCmd::SleepAll, "Sleep everything"));
        }
        entries.push(act(StackCmd::Down, "Down"));
    } else {
        entries.push(Entry::Separator);
        entries.push(act(StackCmd::Up, "Up"));
    }
    Entry::Submenu { title, entries }
}

/// What decides a rebuild: the menu with its countdowns left out. Two menus with the same
/// signature look the same but for a detail's seconds.
#[must_use]
pub fn signature(entries: &[Entry]) -> Vec<Entry> {
    entries.iter().map(masked).collect()
}

fn masked(e: &Entry) -> Entry {
    let quiet = |it: &Item| Item {
        detail: String::new(),
        since: None,
        ..it.clone()
    };
    match e {
        Entry::Detail(_) => Entry::Detail(String::new()),
        Entry::Submenu { title, entries } => Entry::Submenu {
            title: title.clone(),
            entries: signature(entries),
        },
        Entry::Item {
            cmd: Cmd::Fix(fix),
            title,
            key,
        } => Entry::Item {
            cmd: Cmd::Fix(Box::new((quiet(&fix.0), fix.1.clone()))),
            title: title.clone(),
            key: key.clone(),
        },
        Entry::Item {
            cmd: Cmd::Show(it),
            title,
            key,
        } => Entry::Item {
            cmd: Cmd::Show(Box::new(quiet(it))),
            title: title.clone(),
            key: key.clone(),
        },
        other => other.clone(),
    }
}

/// The menu as text, one line an entry, a submenu's lines indented under it: what the native menu shows, for
/// tests and evidence (a status item's menu cannot be captured offscreen).
#[must_use]
pub fn text(entries: &[Entry]) -> String {
    let mut out = String::new();
    write_text(&mut out, entries, 0);
    out
}

fn write_text(out: &mut String, entries: &[Entry], depth: usize) {
    let pad = "    ".repeat(depth);
    for e in entries {
        let line = match e {
            Entry::Item { title, key, .. } if key.is_empty() => title.clone(),
            Entry::Item { title, key, .. } => format!("{title}    {}", key_hint(key)),
            Entry::Note(t) | Entry::Detail(t) => format!("({t})"),
            Entry::Header(t) => format!("[{t}]"),
            Entry::Separator => "────────".into(),
            Entry::Submenu { title, .. } => format!("{title}  ▸"),
        };
        out.push_str(&pad);
        out.push_str(&line);
        out.push('\n');
        if let Entry::Submenu { entries, .. } = e {
            write_text(out, entries, depth + 1);
        }
    }
}

/// "⌘," for `,`.
fn key_hint(key: &str) -> String {
    let shifted = key.chars().any(char::is_uppercase);
    format!("⌘{}{}", if shifted { "⇧" } else { "" }, key.to_uppercase())
}
