//! Home's Containers section (direction D, "Home plus a Containers tab"; owner 2026-12-11: "Home is the primary
//! home of stacks, and a place to make sure containers get their due"): under the stacks, the engine's pulse, the
//! way to every container, and a few of them, awake first, each with the address a person copies and what it is
//! part of. Every word is the Containers screen's own (`containers`, `vitals::of`); this only picks and orders.

use serde::Serialize;

use super::state::EngineState;
use super::vitals::{self, Vitals};
use crate::overview::Row;

/// How many containers Home shows before "All N" says there are more.
pub const SHOWN: usize = 4;

/// One container on Home: the Containers screen's row, and what it is part of.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GlanceRow {
    pub row: Row,
    /// `blog · compose`, `market · stack`, `on its own`.
    pub part: String,
}

/// Home's Containers section.
#[derive(Debug, Clone, PartialEq)]
pub enum Glance {
    /// No engine answers (not installed, or its daemon not running): one line of invitation.
    Invite(String),
    /// The engine, its pulse and a few of its containers.
    Engine {
        /// The engine corner's words and meters (state and clock, VM memory, CPU).
        pulse: Vitals,
        /// The engine is not awake: its rows are drawn dimmed.
        asleep: bool,
        /// Every container the engine holds, stopped ones too: "All N".
        all: usize,
        /// Up to [`SHOWN`], awake first, in the Containers screen's order otherwise.
        rows: Vec<GlanceRow>,
    },
}

/// What a group's container is part of, from the group's own words.
fn part(title: &str, sub: &str) -> String {
    if sub.starts_with("compose") {
        format!("{title} · compose")
    } else if sub.starts_with("a stack") {
        format!("{title} · stack")
    } else {
        "on its own".to_owned()
    }
}

/// The rows Home shows: awake first (the sort is stable, so the screen's order stands within each), at most
/// [`SHOWN`].
pub fn pick(rows: &mut Vec<GlanceRow>) {
    rows.sort_by_key(|r| !r.row.awake);
    rows.truncate(SHOWN);
}

/// A Home container row's key among the stacks' keys, so one selection walks both lists.
const KEY: &str = "home-container:";

/// The key of the Home row for the container `name`.
#[must_use]
pub fn key(name: &str) -> String {
    format!("{KEY}{name}")
}

/// The container a Home row's key names; `None` for a stack's key.
#[must_use]
pub fn container(key: &str) -> Option<&str> {
    key.strip_prefix(KEY)
}

/// Every row the arrow keys walk on Home, in order: the stacks, then the section's containers.
#[must_use]
pub fn keys<'a>(stacks: impl Iterator<Item = &'a str>, g: &Glance) -> Vec<String> {
    let mut out: Vec<String> = stacks.map(str::to_owned).collect();
    if let Glance::Engine { rows, .. } = g {
        out.extend(rows.iter().map(|r| key(&r.row.name)));
    }
    out
}

/// The key `by` rows from `at` (held at either end); the first row when `at` is not one of them.
#[must_use]
pub fn step(keys: &[String], at: Option<&str>, by: isize) -> Option<String> {
    let Some(i) = at.and_then(|a| keys.iter().position(|k| k == a)) else {
        return keys.first().cloned();
    };
    let j = i
        .saturating_add_signed(by)
        .min(keys.len().saturating_sub(1));
    keys.get(j).cloned()
}

/// The section as of `now_ms`.
#[must_use]
pub fn glance(e: &EngineState, now_ms: u64) -> Glance {
    let Some(v) = &e.engine else {
        return Glance::Invite(doze_containers_view::home::day_one(None));
    };
    let page = super::containers(e, false, now_ms);
    let mut rows: Vec<GlanceRow> = page
        .groups
        .iter()
        .flat_map(|g| {
            g.rows.iter().map(|r| GlanceRow {
                row: r.clone(),
                part: part(&g.title, &g.sub),
            })
        })
        .collect();
    pick(&mut rows);
    Glance::Engine {
        pulse: vitals::of(e, now_ms),
        asleep: v.vm != doze_containers_client::control::VmPhase::Awake,
        all: e.containers.len(),
        rows,
    }
}

#[cfg(test)]
#[path = "glance_tests.rs"]
mod tests;
