//! The stack page's views, in the switch's order: four boards of the stack, and its setup as written.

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

/// The views' keys (1–5) on the page.
pub(super) fn keys(d: gpui::Div, cx: &mut Context<OverviewView>) -> gpui::Div {
    d.on_action(cx.listener(|this, _: &ViewTiles, _, cx| this.set_view(View::Tiles, cx)))
        .on_action(cx.listener(|this, _: &ViewList, _, cx| this.set_view(View::List, cx)))
        .on_action(cx.listener(|this, _: &ViewMap, _, cx| this.set_view(View::Map, cx)))
        .on_action(cx.listener(|this, _: &ViewGrid, _, cx| this.set_view(View::Grid, cx)))
        .on_action(cx.listener(|this, _: &ViewSetup, _, cx| this.set_view(View::Setup, cx)))
}
