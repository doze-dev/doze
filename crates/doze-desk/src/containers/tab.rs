//! The Containers tab: its side list, the containers by group as List rows, the
//! images and volumes, the engine's page, and one container's page as the cards a service's page has.

use doze_containers_client::control::{ContainerPhase, VmPhase};
use doze_containers_view::Container;
use doze_containers_view::machine::{self, DiskPart, Memory, Warm, WarmControl};
use doze_containers_view::shelf::{self, ImageLine, VolumeLine};
use doze_containers_view::{Invocation, Os, Tone, commands, container, ending, list, page, wake};
use serde::Serialize;

use super::home::{EngineLine, dot};
use super::state::EngineState;
use crate::overview::{Look, Row};
use crate::page::parts::Kv;

/// The tab's four pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    /// The containers, by group.
    #[default]
    Containers,
    /// What the engine holds to run them.
    Images,
    /// What they keep.
    Volumes,
    /// The engine itself.
    Engine,
}

impl Pane {
    /// The four, in the side list's order.
    pub const ALL: [Pane; 4] = [Pane::Containers, Pane::Images, Pane::Volumes, Pane::Engine];

    /// Its title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Pane::Containers => "Containers",
            Pane::Images => "Images",
            Pane::Volumes => "Volumes",
            Pane::Engine => "Engine",
        }
    }
}

/// One entry of the tab's side list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SideItem {
    /// Which page.
    pub pane: Pane,
    /// Its title.
    pub title: &'static str,
    /// How many it lists; nothing for the engine.
    pub count: Option<usize>,
}

/// The side list: each page with its count.
#[must_use]
pub fn side(e: &EngineState) -> Vec<SideItem> {
    Pane::ALL
        .into_iter()
        .map(|pane| SideItem {
            pane,
            title: pane.title(),
            count: match pane {
                Pane::Containers => Some(super::Census::of(e).all),
                Pane::Images => Some(e.images.len()),
                Pane::Volumes => Some(e.volumes.len()),
                Pane::Engine => None,
            },
        })
        .collect()
}

/// One group of the list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListGroup {
    /// Which group it is, as the list keeps it folded or not: `compose/blog`, `stack/market`, `own`.
    pub key: String,
    /// `blog`, `market`, `On their own`.
    pub title: String,
    /// `compose · ~/code/blog`, `a stack · also on its own tab`.
    pub sub: String,
    /// Its containers, as the stack List view's rows.
    pub rows: Vec<Row>,
    /// A Compose project's count and its buttons (`super::project`); none for a stack, whose tab owns it, or for
    /// the containers on their own.
    pub project: Option<super::project::Project>,
}

/// The Containers page.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ListPage {
    /// `4 awake · 1 asleep · 1 stopped · 196 MB`.
    pub summary: String,
    /// The groups: Compose projects, stacks, the rest.
    pub groups: Vec<ListGroup>,
}

/// A row's look: its mark, and the state word alone (`stopped`, `crashed`, not the code: the row has no room).
fn look(c: &Container, tone: Tone, glyph: &'static str) -> Look {
    Look {
        word: ending::word(c),
        glyph,
        tone: tone.as_str(),
    }
}

fn row(r: &list::ListRow, c: &Container) -> Row {
    let trouble = r.row.tone == Tone::Bad;
    Row {
        name: r.row.name.clone(),
        kind: "container".to_owned(),
        look: look(c, r.row.tone, r.row.mark.glyph),
        engine: r.row.image.clone(),
        mem: r.row.memory.words(),
        because: r.reason.clone().unwrap_or_default(),
        because_tone: if trouble {
            "bad"
        } else if matches!(c.phase, ContainerPhase::Dozing | ContainerPhase::Waking) {
            "warn"
        } else {
            "dim"
        },
        awake: container::is_awake(c),
        trouble,
        address: r.row.address.clone(),
        on: r.on,
        ..Row::default()
    }
}

/// The Containers page as of `now_ms`; `all` shows the stopped ones too (the Containers screen always asks for them,
/// its filter narrowing; Home's glance leaves them out).
#[must_use]
pub fn containers(e: &EngineState, all: bool, now_ms: u64) -> ListPage {
    let home = doze_display::home();
    let groups = list::groups(
        &e.containers,
        e.engine.as_ref(),
        all,
        now_ms,
        doze_containers_view::home::At {
            home: home.as_deref(),
            here: e.here,
        },
    );
    ListPage {
        summary: super::Census::of(e).summary(),
        groups: groups
            .iter()
            .map(|g| ListGroup {
                key: super::project::key(&g.kind),
                project: match &g.kind {
                    container::GroupKind::Compose(name) => super::project::of(e, name),
                    _ => None,
                },
                title: g.title.clone(),
                sub: g.sub.clone(),
                rows: g
                    .rows
                    .iter()
                    .filter_map(|r| {
                        let c = e.containers.iter().find(|c| c.name == r.row.name)?;
                        Some(row(r, c))
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// The Images page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImagesPage {
    /// `14 · 9.8 GB · 5.1 GB used by nothing`.
    pub summary: String,
    /// The table.
    pub rows: Vec<ImageLine>,
    /// The clean-up card, when a clean-up would take something.
    pub clean: Option<super::clean::CleanCard>,
}

/// This machine's architecture in the names images use.
#[must_use]
pub fn host_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    }
}

/// The Images page as of `now_ms`; `cleaning`: a clean-up the person asked for is in flight.
#[must_use]
pub fn images(e: &EngineState, now_ms: u64, cleaning: bool) -> ImagesPage {
    let clean_up = e.clean_up();
    ImagesPage {
        summary: shelf::images_summary(&e.images, e.disk.as_ref(), clean_up.as_ref()),
        rows: shelf::images(&e.images, &e.containers, host_arch(), now_ms),
        clean: super::clean::card(clean_up.as_ref(), cleaning),
    }
}

/// The Volumes page: its summary and its table.
#[must_use]
pub fn volumes(e: &EngineState) -> (String, Vec<VolumeLine>) {
    (
        shelf::volumes_summary(&e.volumes),
        shelf::volumes(&e.volumes, &e.containers),
    )
}

/// What the Engine page's head button does. Its word is [`EngineVerb::label`]; a surface acts on which it is,
/// never on the word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineVerb {
    /// Puts the VM to sleep. `asks`: containers run, so the person is asked first.
    Sleep {
        /// Whether to ask first.
        asks: bool,
    },
    /// Wakes the VM.
    Wake,
}

impl EngineVerb {
    /// The word on the button; a verb that asks first ends in an ellipsis.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            EngineVerb::Sleep { asks: true } => "Sleep now…",
            EngineVerb::Sleep { asks: false } => "Sleep now",
            EngineVerb::Wake => "Wake",
        }
    }

    /// Whether it puts the VM to sleep.
    #[must_use]
    pub const fn sleeps(self) -> bool {
        matches!(self, EngineVerb::Sleep { .. })
    }
}

/// The Engine page.
#[derive(Debug, Clone, PartialEq)]
pub struct EnginePage {
    /// The pill beside the title: `awake 41m`.
    pub pill: EngineLine,
    /// `4 awake · woke in 431 ms for docker compose up`.
    pub detail: String,
    /// The virtual machine is that of another version: what ends it and what to start then, whole; empty otherwise.
    pub other_machine: String,
    /// The head's button: `Sleep now…` (it asks while containers run), `Sleep now`, or `Wake`.
    pub verb: Option<EngineVerb>,
    /// The Memory card.
    pub memory: Memory,
    /// The Staying warm card.
    pub warm: Warm,
    /// The Limits and Network cards: the settings a person changes (`super::settings`).
    pub settings: super::settings::Cards,
    /// The Disk card's parts; empty until the engine said what it holds.
    pub disk: Vec<DiskPart>,
    /// `Version 0.1.2`.
    pub version: String,
}

/// The Engine page as of `now_ms`; nothing when no engine has answered.
#[must_use]
pub fn engine(e: &EngineState, now_ms: u64) -> Option<EnginePage> {
    let v = e.engine.as_ref()?;
    let pill = machine::pill(v, now_ms);
    // The containers' own counts, as the tab's head and the status line say them: the engine's `running` is sent
    // only when its phase moves, so it can be behind the list.
    let mut parts = vec![super::vitals::counts(e)];
    if let Some(shown) = wake::latest(v.last_wake.as_ref(), &e.containers) {
        parts.push(wake::line(&shown, &e.containers, &Invocation::DOZE, false).plain());
    }
    parts.retain(|p| !p.is_empty());
    let detail = parts.join(" · ");
    Some(EnginePage {
        pill: EngineLine {
            dot: dot(pill.mark.tone),
            text: pill.text,
        },
        detail,
        other_machine: super::needs::other_machine(e),
        verb: commands::of_engine(v, &Invocation::DOZE).map(|c| match (v.vm, c.asks) {
            (VmPhase::Awake, asks) => EngineVerb::Sleep { asks },
            _ => EngineVerb::Wake,
        }),
        memory: machine::memory(v),
        warm: machine::warm(v, WarmControl::Settable),
        settings: super::settings::cards(e),
        disk: e.disk.as_ref().map(machine::disk).unwrap_or_default(),
        version: format!("Version {}", v.version),
    })
}

/// One container's page: the view's page, with its cards as the rows a service's cards take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerPage {
    /// The page as the view says it.
    pub page: page::Page,
    /// The title of the group the list shows it under (`blog`, `On their own`): its page's breadcrumb.
    pub group: String,
    /// The pill's words: how it stands, or how it ended (`killed (137)`, `out of memory (137)` only when the engine
    /// says so), as doze-containers-view says it.
    pub pill: String,
    /// The pill's dot.
    pub dot: &'static str,
    /// Reach it.
    pub reach: Vec<Kv>,
    /// The state card's facts.
    pub sleep: Vec<Kv>,
    /// Vitals.
    pub vitals: Vec<Kv>,
    /// What it was asked to be: command, environment, mounts, networks, restart (doze-containers-view's details).
    pub details: doze_containers_view::details::Details,
    /// What the person asked of it that the engine has not shown done (`super::pending`): its button says so.
    pub busy: Option<crate::act::Busy>,
}

fn kvs(facts: &[page::Fact]) -> Vec<Kv> {
    facts
        .iter()
        .map(|f| Kv {
            k: f.k.to_owned(),
            v: f.v.clone(),
            // What Copy takes: a web address with its scheme, the host side of a published port, else the value.
            copy: match (f.mono, f.copy.is_empty()) {
                (true, false) => f.copy.clone(),
                (true, true) => f.v.split(" → ").next().unwrap_or(&f.v).to_owned(),
                (false, _) => String::new(),
            },
            mono: f.mono,
            dim: false,
            note: f.note.clone(),
        })
        .collect()
}

/// The page of the container named `name`, as of `now_ms`; nothing when the engine has no such container. Whether its
/// name needs no port is `e.here`, as for the list.
#[must_use]
pub fn container_page(e: &EngineState, name: &str, now_ms: u64) -> Option<ContainerPage> {
    let c = e.containers.iter().find(|c| c.name == name)?;
    let p = page::page(
        c,
        &page::About {
            containers: &e.containers,
            engine: e.engine.as_ref(),
            volumes: &e.volumes,
            images: &e.images,
            now_ms,
            os: Os::here(),
            here: e.here,
            inv: doze_containers_view::Invocation::DOZE,
            stack_off: e.stack_off.contains(&c.name),
        },
    );
    Some(ContainerPage {
        pill: ending::ending(c).unwrap_or_else(|| p.state.clone()),
        group: list::group_title(&container::GroupKind::of(c)),
        dot: dot(p.mark.tone),
        reach: kvs(&p.reach),
        sleep: kvs(&p.sleep),
        vitals: kvs(&p.vitals),
        details: doze_containers_view::details::details(c, doze_display::home().as_deref()),
        busy: None,
        page: p,
    })
}

#[cfg(test)]
#[path = "tab_tests.rs"]
mod tests;
