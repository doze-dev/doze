//! The stack page's views: four boards of the stack, in the switch's order, and its setup as written (the head's
//! doze.hcl link, not the switch).

use gpui::{Context, InteractiveElement as _};

use super::OverviewView;
use crate::actions::{ViewGrid, ViewList, ViewMap, ViewSetup, ViewTiles};

/// The overview's views, in the switch's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum View {
    #[default]
    Tiles,
    List,
    Map,
    Grid,
    /// The stack's config files as written, read-only (`setup`).
    Setup,
}

impl View {
    pub(crate) const ALL: [View; 5] = [View::Tiles, View::List, View::Map, View::Grid, View::Setup];
    /// The switch's views: the ways to see the stack's services (1–4). Setup is its file, reached by the head's link.
    pub(crate) const BOARDS: [View; 4] = [View::Tiles, View::List, View::Map, View::Grid];

    pub(crate) fn word(self) -> &'static str {
        match self {
            View::Tiles => "tiles",
            View::List => "list",
            View::Map => "map",
            View::Grid => "grid",
            View::Setup => "setup",
        }
    }

    pub(crate) fn parse(w: &str) -> Option<View> {
        View::ALL.into_iter().find(|v| v.word() == w)
    }
}

/// The views' keys on the page: 1–4 the boards, 5 the setup.
pub(super) fn keys(d: gpui::Div, cx: &mut Context<OverviewView>) -> gpui::Div {
    d.on_action(cx.listener(|this, _: &ViewTiles, _, cx| this.set_view(View::Tiles, cx)))
        .on_action(cx.listener(|this, _: &ViewList, _, cx| this.set_view(View::List, cx)))
        .on_action(cx.listener(|this, _: &ViewMap, _, cx| this.set_view(View::Map, cx)))
        .on_action(cx.listener(|this, _: &ViewGrid, _, cx| this.set_view(View::Grid, cx)))
        .on_action(cx.listener(|this, _: &ViewSetup, _, cx| this.set_view(View::Setup, cx)))
}

#[cfg(test)]
mod tests {
    use super::View;

    #[test]
    fn the_switch_holds_the_boards_and_setup_stays_reachable() {
        assert_eq!(
            View::BOARDS,
            [View::Tiles, View::List, View::Map, View::Grid]
        );
        assert!(!View::BOARDS.contains(&View::Setup));
        assert_eq!(View::parse("setup"), Some(View::Setup));
    }
}
