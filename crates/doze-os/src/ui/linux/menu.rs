//! The menu as `com.canonical.dbusmenu` tells it: a tree of numbered lines, each a few properties.
//!
//! Numbers. Each menu the app sets numbers its lines anew, so a click that was on its way when the menu changed is still the
//! line that was clicked, never the one now in its place ([`KEPT`] menus back).
//!
//! An open menu is left alone. A menu may change every second while a stack runs, and a desktop that is told rebuilds
//! what is on screen, closing the submenu under the pointer. So while the menu is open the newest one waits, and
//! is told when it closes, or when it is opened again.
//!
//! Desktops differ in what they say of that. Some say `opened` and `closed`. Others (Xfce) only ask `AboutToShow` each time
//! the menu opens, and never say that it closed: there it counts as open until a line is chosen, or until nothing has
//! been heard of it for [`HOLD`].

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use zbus::zvariant::{Array, Signature, Structure, StructureBuilder, Value};

use super::super::MenuEntry;

/// How many menus back a click is still understood.
const KEPT: usize = 8;

/// How long after its last sign a menu that was about to show counts as open, where the desktop does not say.
const HOLD: Duration = Duration::from_mins(1);

/// A line's properties, by name.
pub(super) type Props = HashMap<&'static str, Value<'static>>;

/// One menu's lines, in the order they are read, each with where it hangs: a line's number is its place in here, from 1
/// (0 is the menu itself).
#[derive(Debug, Clone, Default)]
struct Sheet {
    /// Which menu this is, counted from 1; it says so to the desktop as its revision.
    revision: u32,
    lines: Vec<Line>,
}

#[derive(Debug, Clone)]
struct Line {
    parent: usize,
    what: What,
    title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Item(u32),
    Note,
    Header,
    Separator,
    Submenu,
}

impl Sheet {
    fn new(revision: u32, entries: &[MenuEntry]) -> Sheet {
        let mut s = Sheet {
            revision,
            lines: Vec::new(),
        };
        s.add(0, entries);
        s
    }

    fn add(&mut self, parent: usize, entries: &[MenuEntry]) {
        for e in entries {
            let (what, title, under): (What, &str, &[MenuEntry]) = match e {
                MenuEntry::Item { id, title, .. } => (What::Item(*id), title, &[]),
                MenuEntry::Note(t) => (What::Note, t, &[]),
                MenuEntry::Header(t) => (What::Header, t, &[]),
                MenuEntry::Separator => (What::Separator, "", &[]),
                MenuEntry::Submenu { title, entries } => (What::Submenu, title, entries),
            };
            self.lines.push(Line {
                parent,
                what,
                title: title.to_owned(),
            });
            self.add(self.lines.len(), under);
        }
    }

    /// The upper half of this menu's line numbers. A number is a positive `i32`, so 15 bits.
    fn half(&self) -> i32 {
        i32::try_from(self.revision % 0x7fff).unwrap_or(0) + 1
    }

    fn number(&self, place: usize) -> i32 {
        if place == 0 {
            return 0;
        }
        (self.half() << 16) | i32::try_from(place & 0xffff).unwrap_or(0)
    }

    /// The place of the line numbered `id`, if it is one of this menu's.
    fn place(&self, id: i32) -> Option<usize> {
        let place = usize::try_from(id & 0xffff).ok()?;
        (id == 0 || (id >> 16 == self.half() && (1..=self.lines.len()).contains(&place)))
            .then_some(place)
    }

    fn line(&self, place: usize) -> Option<&Line> {
        self.lines.get(place.checked_sub(1)?)
    }

    fn under(&self, parent: usize) -> impl Iterator<Item = (usize, &Line)> {
        self.lines
            .iter()
            .enumerate()
            .filter(move |(_, l)| l.parent == parent)
            .map(|(i, l)| (i + 1, l))
    }

    fn props(&self, place: usize) -> Props {
        let mut p = Props::new();
        let Some(l) = self.line(place) else {
            p.insert("children-display", "submenu".into());
            return p;
        };
        if l.what == What::Separator {
            p.insert("type", "separator".into());
            return p;
        }
        // One underscore marks the letter to press; two are an underscore.
        p.insert("label", l.title.replace('_', "__").into());
        match l.what {
            // The protocol has no header: a line that cannot be chosen, as a note is.
            What::Note | What::Header => {
                p.insert("enabled", false.into());
            }
            What::Submenu => {
                p.insert("children-display", "submenu".into());
            }
            What::Item(_) | What::Separator => {}
        }
        p
    }

    /// `(ia{sv}av)`: the line and, `depth` levels down (all of them when negative), what is under it.
    fn tree(&self, place: usize, depth: i32) -> Option<Structure<'static>> {
        let mut under = Array::new(&Signature::Variant);
        if depth != 0 {
            for (i, _) in self.under(place) {
                under
                    .append(Value::Value(Box::new(self.tree(i, depth - 1)?.into())))
                    .ok()?;
            }
        }
        StructureBuilder::new()
            .add_field(self.number(place))
            .add_field(self.props(place))
            .append_field(Value::Array(under))
            .build()
            .ok()
    }

    fn write(&self, parent: usize, depth: usize, out: &mut String) {
        for (i, l) in self.under(parent) {
            out.extend(std::iter::repeat_n("  ", depth));
            match l.what {
                What::Item(id) => out.push_str(&format!("{} {id:x}", l.title)),
                What::Note => out.push_str(&format!("{} (disabled)", l.title)),
                What::Header => out.push_str(&format!("[{}]", l.title)),
                What::Separator => out.push_str("----"),
                What::Submenu => out.push_str(&format!("{} >", l.title)),
            }
            out.push('\n');
            self.write(i, depth + 1, out);
        }
    }
}

/// Whether the menu is on screen, as far as the desktop says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    No,
    /// The desktop said it opened, so it will say that it closed.
    Said,
    /// It was about to show, and may be open until then.
    Until(Instant),
}

/// The app's menu, and what the desktop has been told of it.
#[derive(Debug)]
pub(super) struct Menu {
    /// What the desktop is told.
    told: Sheet,
    /// The newest menu, while the told one is open on screen.
    waiting: Option<Sheet>,
    open: Open,
    /// The ones told before, newest first.
    before: VecDeque<Sheet>,
    count: u32,
}

impl Menu {
    pub(super) fn new(entries: &[MenuEntry]) -> Menu {
        Menu {
            told: Sheet::new(1, entries),
            waiting: None,
            open: Open::No,
            before: VecDeque::new(),
            count: 1,
        }
    }

    pub(super) fn set(&mut self, entries: &[MenuEntry], now: Instant) {
        self.count = self.count.wrapping_add(1);
        self.waiting = Some(Sheet::new(self.count, entries));
        self.let_go(now);
    }

    /// When a waiting menu is to be told though nothing was heard: the time to [`Menu::let_go`].
    pub(super) fn deadline(&self) -> Option<Instant> {
        match self.open {
            Open::Until(t) if self.waiting.is_some() => Some(t),
            _ => None,
        }
    }

    /// Tells the waiting menu unless the one on screen is still open.
    pub(super) fn let_go(&mut self, now: Instant) {
        if matches!(self.open, Open::Until(t) if t <= now) {
            self.open = Open::No;
        }
        if self.open == Open::No {
            self.turn();
        }
    }

    /// Tells the waiting menu, if one waits; whether one did.
    fn turn(&mut self) -> bool {
        let Some(next) = self.waiting.take() else {
            return false;
        };
        self.before
            .push_front(std::mem::replace(&mut self.told, next));
        self.before.truncate(KEPT);
        true
    }

    pub(super) fn revision(&self) -> u32 {
        self.told.revision
    }

    /// The desktop is about to open the menu, or a submenu of it: whether what it holds is out of date.
    pub(super) fn about_to_show(&mut self, id: i32, now: Instant) -> bool {
        if id != 0 {
            self.stirs(now);
            return false;
        }
        if self.open != Open::Said {
            self.open = Open::Until(now + HOLD);
        }
        self.turn()
    }

    /// The desktop said `what` of the line `id`, or of the menu itself. A submenu's opening is not the menu's.
    pub(super) fn event(&mut self, id: i32, what: &str, now: Instant) {
        match (id, what) {
            (0, "opened") => {
                self.open = Open::Said;
                self.turn();
            }
            // Choosing a line closes the menu.
            (0, "closed") | (_, "clicked") => {
                self.open = Open::No;
                self.turn();
            }
            _ => self.stirs(now),
        }
    }

    /// A sign that the menu is still open, where the desktop does not say.
    fn stirs(&mut self, now: Instant) {
        if let Open::Until(t) = &mut self.open {
            *t = now + HOLD;
        }
    }

    fn sheets(&self) -> impl Iterator<Item = &Sheet> {
        std::iter::once(&self.told).chain(&self.before)
    }

    fn at(&self, id: i32) -> Option<(&Sheet, usize)> {
        self.sheets().find_map(|s| Some((s, s.place(id)?)))
    }

    /// What the line `id` was given to be told by, if it is a command's.
    pub(super) fn pick(&self, id: i32) -> Option<u32> {
        let (sheet, place) = self.at(id)?;
        match sheet.line(place)?.what {
            What::Item(id) => Some(id),
            _ => None,
        }
    }

    pub(super) fn knows(&self, id: i32) -> bool {
        self.at(id).is_some()
    }

    pub(super) fn layout(&self, id: i32, depth: i32) -> Option<Structure<'static>> {
        let (sheet, place) = self.at(id)?;
        sheet.tree(place, depth)
    }

    pub(super) fn props(&self, id: i32) -> Option<Props> {
        let (sheet, place) = self.at(id)?;
        Some(sheet.props(place))
    }

    /// Every line's number, the menu itself first.
    pub(super) fn numbers(&self) -> Vec<i32> {
        (0..=self.told.lines.len())
            .map(|p| self.told.number(p))
            .collect()
    }

    fn newest(&self) -> &Sheet {
        self.waiting.as_ref().unwrap_or(&self.told)
    }

    pub(super) fn text(&self) -> String {
        let mut out = String::new();
        self.newest().write(0, 0, &mut out);
        out
    }

    /// The command at `path`: titles from the top down, each a line's title, its start, or words in it.
    pub(super) fn find(&self, path: &[&str]) -> Result<(u32, String), String> {
        let sheet = self.newest();
        let mut at = 0;
        for want in path {
            let by = |f: &dyn Fn(&str) -> bool| {
                sheet
                    .under(at)
                    .find(|(_, l)| l.what != What::Separator && f(&l.title))
                    .map(|(i, _)| i)
            };
            at = by(&|t| t == *want)
                .or_else(|| by(&|t| t.starts_with(want)))
                .or_else(|| by(&|t| t.contains(want)))
                .ok_or_else(|| format!("no line {want:?}"))?;
        }
        match sheet.line(at) {
            Some(Line {
                what: What::Item(id),
                title,
                ..
            }) => Ok((*id, title.clone())),
            Some(l) => Err(format!("{:?} is not a command", l.title)),
            None => Err("no line named".to_owned()),
        }
    }
}
