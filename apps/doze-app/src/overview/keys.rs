//! The keys bar of a stack's page, for the view in force: each chip from the action table.

use gpui::IntoElement;

use super::{OverviewView, View};
use crate::kit::{chip_of, keys_bar};
use crate::theme::Tokens;

/// The keys bar for the view in force.
/// `held` is the Map's selection and whether a focus view (a neighbourhood, only trouble) is open.
pub(super) fn keys(
    t: &Tokens,
    v: &OverviewView,
    (lit, lens, small): (bool, bool, bool),
    starting: bool,
) -> impl IntoElement {
    let arrows = |up: &str, down: &str| format!("{}{}", chip_of(up), chip_of(down));
    let (keys, note): (Vec<(String, &str)>, &str) = if v.view == View::Setup {
        super::setup::keys()
    } else if starting || v.home.stopped.is_some() {
        let gone = v.home.stopped.as_ref().is_some_and(|s| !s.gone.is_empty());
        not_up_keys(starting || gone, v.still_runs())
    } else {
        match v.view {
            View::Map if small => small_map_keys(lit),
            View::Map => map_keys(lit, lens),
            // Nothing to cross: no rows to move over, wake or open; the ways to what does show these services.
            View::Grid if v.home.grid.empty.is_some() => (
                vec![
                    (chip_of("List"), "list"),
                    (chip_of("Map"), "map"),
                    (chip_of("Edit doze.hcl"), "edit doze.hcl"),
                ],
                "the Grid fills in once an app refers to something",
            ),
            View::Grid => (
                vec![
                    (
                        ["Cell above", "Cell below", "Cell left", "Cell right"]
                            .iter()
                            .map(|l| chip_of(l))
                            .collect::<String>(),
                        "move",
                    ),
                    (chip_of("Wake or sleep"), "wake / sleep the row"),
                    (chip_of("Open what the cell names"), "open"),
                    (chip_of("Open the row"), "open the row"),
                    (chip_of("Filter rows"), "filter rows"),
                ],
                "reads like a table: a row needs each column it has a dot in",
            ),
            _ => (
                vec![
                    (arrows("Service above", "Service below"), "move"),
                    (chip_of("Wake or sleep"), "wake / sleep"),
                    (chip_of("Pin awake"), "pin"),
                    (chip_of("Open the service"), "open"),
                    (chip_of("Its logs"), "logs"),
                    (chip_of("Copy the address"), "copy address"),
                    (chip_of("Filter"), "filter"),
                    (chip_of("Close"), "home"),
                ],
                if v.home.vitals.state.shared > 0 {
                    "↵ on a shared one opens it in Containers"
                } else {
                    "from Home: click a stack"
                },
            ),
        }
    };
    keys_bar(t, &keys, note)
}

/// Of a stack that is not up.
fn not_up_keys(starting: bool, still_runs: bool) -> (Vec<(String, &'static str)>, &'static str) {
    match starting || still_runs {
        true => moving_keys(),
        false => stopped_keys(),
    }
}

/// Of a stack on its way up, not all stopped, or whose files are gone: no start is offered. What it starts with is chosen, or what still runs is
/// to be stopped first; the page has the button.
fn moving_keys() -> (Vec<(String, &'static str)>, &'static str) {
    let arrows = chip_of("Service above") + &chip_of("Service below");
    let keys = vec![
        (arrows, "move"),
        (chip_of("Filter"), "filter"),
        (chip_of("Close"), "home"),
    ];
    (keys, "")
}

fn stopped_keys() -> (Vec<(String, &'static str)>, &'static str) {
    let arrows = chip_of("Service above") + &chip_of("Service below");
    let keys = vec![
        (arrows, "move"),
        (chip_of("Wake or sleep"), "start with this one"),
        (chip_of("Up as last time"), "up as last time"),
        (chip_of("Choose what starts…"), "choose what starts"),
        (chip_of("Filter"), "filter"),
        (chip_of("Close"), "home"),
    ];
    (keys, "nothing runs while the stack is down")
}

/// A small map's keys and note, as Go's flow has them: a click selects, ⏎ opens the selection.
fn small_map_keys(lit: bool) -> (Vec<(String, &'static str)>, &'static str) {
    let arrows = ["Card above", "Card below", "Card left", "Card right"]
        .iter()
        .map(|l| chip_of(l))
        .collect::<String>();
    (
        vec![
            (arrows, "move"),
            (chip_of("Wake or sleep"), "wake / sleep"),
            (chip_of("Pin awake"), "pin"),
            (
                chip_of("Open the service"),
                if lit { "open" } else { "select" },
            ),
            (chip_of("Its logs"), "logs"),
            (
                chip_of("Close"),
                if lit { "clear the selection" } else { "home" },
            ),
        ],
        if lit {
            "selected: its callers, what it needs and what it uses stay lit; the rest steps back"
        } else {
            "click a card to draw its lines"
        },
    )
}

/// The Map's keys and note: what esc does depends on what it holds (a focus view, a selection).
fn map_keys(lit: bool, lens: bool) -> (Vec<(String, &'static str)>, &'static str) {
    let arrows = ["Card above", "Card below", "Card left", "Card right"]
        .iter()
        .map(|l| chip_of(l))
        .collect::<String>();
    let esc = match (lens, lit) {
        (true, _) => "back to the whole map",
        (_, true) => "let go",
        _ => "close",
    };
    let note = if lens {
        "a focus view: the rest of the map is hidden until esc"
    } else if lit {
        "selected: its calls stay lit, the rest steps back"
    } else {
        "hover a card to see its calls · click to keep them"
    };
    (
        vec![
            (arrows, "move"),
            (chip_of("Find a card"), "find"),
            (chip_of("Fit the map"), "fit"),
            (chip_of("Overview on or off"), "overview"),
            (chip_of("Close"), esc),
        ],
        note,
    )
}

#[cfg(test)]
mod tests {
    use super::not_up_keys;

    /// What a start begins with is chosen when it is under way, and what still runs is to be stopped first.
    #[test]
    fn a_stack_that_starts_or_still_runs_offers_no_start() {
        let offers = |starting, still_runs| {
            let (keys, _) = not_up_keys(starting, still_runs);
            keys.iter()
                .any(|(_, what)| *what == "start with this one" || *what == "up as last time")
        };
        assert!(offers(false, false));
        assert!(!offers(true, false) && !offers(false, true));
    }
}
