//! The Containers tab (storyboard app-06 to app-09): its side list, the containers by group as List rows, the
//! images and volumes, the engine's page, and one container's page as the cards a service's page has.

use doze_containers_client::control::{ContainerPhase, ContainerView, VmPhase};
use doze_containers_view::machine::{self, DiskPart, Memory, Warm, WarmControl};
use doze_containers_view::shelf::{self, ImageLine, VolumeLine};
use doze_containers_view::{Invocation, Os, Tone, commands, container, list, page, wake};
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
                Pane::Containers => Some(e.containers.len()),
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
    /// `blog`, `market`, `On their own`.
    pub title: String,
    /// `compose · ~/code/blog`, `a stack · also on its own tab`.
    pub sub: String,
    /// Its containers, as the stack List view's rows.
    pub rows: Vec<Row>,
}

/// The Containers page.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ListPage {
    /// `4 awake · 1 asleep · 1 stopped · 196 MB`.
    pub summary: String,
    /// The groups: Compose projects, stacks, the rest.
    pub groups: Vec<ListGroup>,
    /// Stopped containers left out (shown with "Show stopped").
    pub hidden: usize,
}

fn look(phase: ContainerPhase, tone: Tone, glyph: &'static str) -> Look {
    Look {
        word: container::state_word(phase),
        glyph,
        tone: tone.as_str(),
    }
}

fn row(r: &list::ListRow, c: &ContainerView) -> Row {
    let trouble = r.row.tone == Tone::Bad;
    Row {
        name: r.row.name.clone(),
        kind: "container".to_owned(),
        look: look(c.phase, r.row.tone, r.row.mark.glyph),
        engine: r.row.image.clone(),
        mem: r.row.memory.text(),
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

/// The Containers page as of `now_ms`; `all` shows the stopped ones too.
#[must_use]
pub fn containers(e: &EngineState, all: bool, now_ms: u64) -> ListPage {
    let home = doze_display::home();
    let groups = list::groups(
        &e.containers,
        e.engine.as_ref(),
        all,
        now_ms,
        home.as_deref(),
    );
    let shown: usize = groups.iter().map(|g| g.rows.len()).sum();
    ListPage {
        summary: list::summary(&e.containers).plain(),
        groups: groups
            .iter()
            .map(|g| ListGroup {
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
        hidden: e.containers.len().saturating_sub(shown),
    }
}

/// The Images page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImagesPage {
    /// `14 · 9.8 GB · 5.1 GB used by nothing`.
    pub summary: String,
    /// The table.
    pub rows: Vec<ImageLine>,
    /// The clean-up card's sentence and its button's word, when a clean-up would take something.
    pub clean: Option<(String, String)>,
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

/// The Images page as of `now_ms`.
#[must_use]
pub fn images(e: &EngineState, now_ms: u64) -> ImagesPage {
    ImagesPage {
        summary: shelf::images_summary(&e.images, e.disk.as_ref(), e.dry_run.as_ref()),
        rows: shelf::images(&e.images, &e.containers, host_arch(), now_ms),
        clean: e.dry_run.as_ref().and_then(shelf::clean_up),
    }
}

/// The Volumes page: its summary and its table.
#[must_use]
pub fn volumes(e: &EngineState) -> (String, Vec<VolumeLine>) {
    (
        shelf::volumes_summary(&e.volumes),
        shelf::volumes(&e.volumes),
    )
}

/// The Engine page.
#[derive(Debug, Clone, PartialEq)]
pub struct EnginePage {
    /// The pill beside the title: `awake 41m`.
    pub pill: EngineLine,
    /// `4 running · woke in 431 ms for docker compose up`.
    pub detail: String,
    /// The head's button: `Sleep now…` (it asks while containers run), `Sleep now`, or `Wake`.
    pub verb: Option<&'static str>,
    /// The Memory card.
    pub memory: Memory,
    /// The Staying warm card.
    pub warm: Warm,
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
    let mut detail = format!("{} running", v.running);
    if let Some(shown) = wake::latest(v.last_wake.as_ref(), &e.containers) {
        detail.push_str(" · ");
        detail.push_str(&wake::line(&shown, &e.containers, &Invocation::DOZE, false).plain());
    }
    Some(EnginePage {
        pill: EngineLine {
            dot: dot(pill.mark.tone),
            text: pill.text,
        },
        detail,
        verb: commands::of_engine(v, &Invocation::DOZE).map(|c| match (v.vm, c.asks) {
            (VmPhase::Awake, true) => "Sleep now…",
            (VmPhase::Awake, false) => "Sleep now",
            _ => "Wake",
        }),
        memory: machine::memory(v),
        warm: machine::warm(v, WarmControl::ReadOnly),
        disk: e.disk.as_ref().map(machine::disk).unwrap_or_default(),
        version: format!("Version {}", v.version),
    })
}

/// One container's page: the view's page, with its cards as the rows a service's cards take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerPage {
    /// The page as the view says it.
    pub page: page::Page,
    /// The pill's words: how it stands, or how it ended (the ending seam below).
    pub pill: String,
    /// The pill's dot.
    pub dot: &'static str,
    /// Reach it.
    pub reach: Vec<Kv>,
    /// The state card's facts.
    pub sleep: Vec<Kv>,
    /// Vitals.
    pub vitals: Vec<Kv>,
}

fn kvs(facts: &[page::Fact]) -> Vec<Kv> {
    facts
        .iter()
        .map(|f| Kv {
            k: f.k.to_owned(),
            v: f.v.clone(),
            copy: if f.mono {
                f.v.split(" → ").next().unwrap_or(&f.v).to_owned()
            } else {
                String::new()
            },
            mono: f.mono,
            dim: false,
            note: f.note.clone(),
        })
        .collect()
}

/// THE ENDING SEAM. How a stopped container ended, said by name (`killed (137)`, `crashed (139)`, `out of memory`
/// only when the engine says so): those words have ONE home, the function the terminal-UI track is adding to
/// `doze-containers-view` with `ContainerView.oom`. Until it lands this says nothing of its own, and the pill keeps
/// the view's state word (`exited (137)`): a code is never guessed into a cause here.
fn ending(_c: &ContainerView) -> Option<String> {
    None
}

/// The page of the container named `name`, as of `now_ms`; nothing when the engine has no such container.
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
        },
    );
    Some(ContainerPage {
        pill: ending(c).unwrap_or_else(|| p.state.clone()),
        dot: dot(p.mark.tone),
        reach: kvs(&p.reach),
        sleep: kvs(&p.sleep),
        vitals: kvs(&p.vitals),
        page: p,
    })
}

#[cfg(test)]
#[path = "tab_tests.rs"]
mod tests;
