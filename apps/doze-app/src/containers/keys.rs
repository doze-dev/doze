//! The Containers list's Filter and keys (storyboard app-06): the stack List view's filter box and keys, on a
//! container's rows. What the filter leaves and where the arrows go are doze-desk's
//! (`doze_desk::containers::filter`); this keeps the box, the selection and what each key asks.

use doze_desk::containers::{Ask, Pane, filter};
use doze_desk::shared::{SharedAct, is_key};
use gpui::{Context, IntoElement, Window, div, prelude::*, px};
use gpui_component::input::{Input, InputEvent, InputState};

use super::{ContainersView, PageTab, Shown};
use crate::kit::{chip_of, keys_bar, s};
use crate::theme::{Tokens, ty};
use crate::widgets::Mono as _;

impl ContainersView {
    /// The Filter box, made when the list first shows (an input needs the window).
    pub(super) fn ensure_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            return;
        }
        let i = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
        cx.subscribe(&i, |v: &mut ContainersView, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                v.query = input.read(cx).value().to_string();
                // A filter changes the list's length: a fold's floor would leave blank room under it.
                v.fold_floor = None;
                v.refresh(cx);
            }
        })
        .detach();
        self.filter = Some(i);
    }

    /// `/`: the keys go to the Filter box.
    pub(super) fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_shown() {
            self.ensure_filter(window, cx);
            if let Some(f) = self.filter.clone() {
                f.update(cx, |i, cx| i.focus(window, cx));
            }
        }
    }

    /// Esc on the list with a filter typed: the filter goes, every row comes back.
    pub(super) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.query.is_empty() || !self.list_shown() {
            return false;
        }
        self.query.clear();
        if let Some(f) = self.filter.clone() {
            f.update(cx, |i, cx| i.set_value("", window, cx));
        }
        window.focus(&self.focus, cx);
        self.refresh(cx);
        true
    }

    /// Back to the list from a container's page (its breadcrumb): the whole list, or with `group` the list filtered
    /// to that group by the list's own Filter. The selection stays on the container that was open.
    pub(crate) fn back_to_list(
        &mut self,
        group: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open = None;
        self.pane = Pane::Containers;
        let q = group.unwrap_or_default().to_owned();
        self.ensure_filter(window, cx);
        if let Some(f) = self.filter.clone() {
            f.update(cx, |i, cx| i.set_value(q.clone(), window, cx));
        }
        self.query = q;
        window.focus(&self.focus, cx);
        self.refresh(cx);
        cx.notify();
    }

    /// `z`: the open container, else the selected row, to sleep now, where Sleep now is offered; else says why not.
    pub(super) fn sleep_selected(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.at_hand() else {
            return;
        };
        if is_key(&name) {
            self.shared_press(&name, SharedAct::Sleep, cx);
            return;
        }
        let Some(c) = self.state.containers.iter().find(|c| c.name == name) else {
            return;
        };
        match doze_containers_view::page::sleep_refused(c, self.state.fronted) {
            None => self.ask(Ask::Sleep, &name, false, cx),
            Some(why) => self.say(format!("{name} {why}."), cx),
        }
    }

    /// A shot's list: the Filter typed and focused, and a row selected.
    #[cfg(feature = "capture")]
    pub(crate) fn stage_list(
        &mut self,
        typed: Option<&str>,
        selected: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(q) = typed {
            self.ensure_filter(window, cx);
            if let Some(f) = self.filter.clone() {
                f.update(cx, |i, cx| {
                    i.set_value(q.to_owned(), window, cx);
                    i.focus(window, cx);
                });
            }
            self.query = q.to_owned();
            self.refresh(cx);
        }
        self.selected = selected.map(str::to_owned);
        cx.notify();
    }

    fn list_shown(&self) -> bool {
        self.pane == Pane::Containers && self.open.is_none()
    }

    fn listed(&self) -> Option<&doze_desk::containers::ListPage> {
        match &self.shown {
            Shown::List(p) if self.open.is_none() => Some(p),
            _ => None,
        }
    }

    /// ↑ ↓: the row above or below among those shown.
    pub(super) fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(p) = self.listed() else {
            return;
        };
        let next = filter::step(&filter::names(p), self.selected.as_deref(), by);
        if next.is_some() && next != self.selected {
            self.selected = next;
            cx.notify();
        }
    }

    /// The selected row, while it is shown.
    fn chosen(&self) -> Option<doze_desk::overview::Row> {
        let p = self.listed()?;
        filter::row(p, self.selected.as_deref()?).cloned()
    }

    /// What the keys act on: the container open, else the selected row's (`Row::opens`).
    fn at_hand(&self) -> Option<String> {
        self.open
            .clone()
            .or_else(|| self.chosen().map(|r| r.opens().to_owned()))
    }

    /// ⏎: its page.
    pub(super) fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.chosen() {
            self.open(r.opens(), PageTab::Overview, cx);
        }
    }

    /// `l`: its page at Logs.
    pub(super) fn logs_selected(&mut self, cx: &mut Context<Self>) {
        if self.shared_logs(cx) {
            return;
        }
        if let Some(r) = self.chosen() {
            self.open(r.opens(), PageTab::Logs, cx);
        }
    }

    /// Space: its switch, as a click on it asks.
    pub(super) fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.chosen() {
            self.flip(&r, cx);
        }
    }

    /// A row's switch: Start or Stop; a shared container's turns it off, or on again, for every stack.
    pub(super) fn flip(&mut self, r: &doze_desk::overview::Row, cx: &mut Context<Self>) {
        if !r.shared.is_empty() {
            let act = if r.on { SharedAct::Off } else { SharedAct::On };
            self.shared_press(&r.shared, act, cx);
            return;
        }
        let ask = if r.on { Ask::Stop } else { Ask::Start };
        self.ask(ask, &r.name, false, cx);
    }

    /// `y`: its address, as the stack List copies one.
    pub(super) fn copy_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.chosen() {
            self.copy_named(r.opens(), cx);
        }
    }

    /// Copies the address of the container `name` (`y`, its ⋯ menu's Copy address).
    pub(crate) fn copy_named(&mut self, name: &str, cx: &mut Context<Self>) {
        let (at, name) = (self.address_of(name), self.row_name(name));
        match at {
            None => self.say(format!("{name} has no address to copy."), cx),
            Some(a) => {
                crate::outward::copy(cx, &a.copy);
                self.say(format!("copied the address of {name} to the clipboard"), cx);
            }
        }
    }

    /// `o`: the selected container's address, opened (or copied when it is not a web server's).
    pub(super) fn open_selected_address(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.chosen() {
            self.open_address(r.opens(), cx);
        }
    }

    /// `r`: the selected container, restarted where Restart is offered; else says why not.
    pub(super) fn restart_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(image) = self.at_hand().filter(|n| is_key(n)) {
            self.shared_press(&image, SharedAct::Restart, cx);
            return;
        }
        let Some(r) = self.chosen() else {
            return;
        };
        if self.can_restart(&r.name) {
            self.restart(&r.name, cx);
        } else {
            self.say(
                format!("{} is not awake, or its stack restarts it.", r.name),
                cx,
            );
        }
    }

    /// ⌫: the selected container, removed behind the Undo bar (a doze stack's asks first).
    pub(super) fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.chosen() else {
            return;
        };
        if r.shared.is_empty() {
            self.ask_remove(&r.name, cx);
        } else {
            let said =
                "is shared: it goes when no stack asks for it any more. Reset… deletes its data.";
            self.say(format!("{} {said}", r.name), cx);
        }
    }
}

/// The list's row keys on the tab's root: each asks of the selected row (keys bar, ⌘/ help).
pub(super) fn row_actions(
    d: gpui::Stateful<gpui::Div>,
    cx: &mut Context<ContainersView>,
) -> gpui::Stateful<gpui::Div> {
    use crate::actions::{
        CopyAddress, FilterRows, MoveDown, MoveUp, OpenAddress, OpenService, RemoveStack,
        RestartIt, RowLogs, ToggleService,
    };
    d.on_action(cx.listener(|v, _: &MoveUp, _, cx| v.step(-1, cx)))
        .on_action(cx.listener(|v, _: &MoveDown, _, cx| v.step(1, cx)))
        .on_action(cx.listener(|v, _: &FilterRows, window, cx| v.focus_filter(window, cx)))
        .on_action(cx.listener(|v, _: &OpenService, _, cx| v.open_selected(cx)))
        .on_action(cx.listener(|v, _: &ToggleService, _, cx| v.toggle_selected(cx)))
        .on_action(cx.listener(|v, _: &RowLogs, _, cx| v.logs_selected(cx)))
        .on_action(cx.listener(|v, _: &CopyAddress, _, cx| v.copy_selected(cx)))
        .on_action(cx.listener(|v, _: &OpenAddress, _, cx| v.open_selected_address(cx)))
        .on_action(cx.listener(|v, _: &RestartIt, _, cx| v.restart_selected(cx)))
        .on_action(cx.listener(|v, _: &RemoveStack, _, cx| v.remove_selected(cx)))
}

/// The Filter box in the list's head: the stack List's box, its key in a quiet chip.
pub(super) fn filter_box(t: &Tokens, v: &ContainersView, focused: bool) -> Option<gpui::Div> {
    let input = v.filter.as_ref()?;
    let (frame, moving) = crate::widgets::input_frame(t, "containers/filter", focused);
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            // It gives way in a narrow window, down to room for a word or two.
            .w(px(220.))
            .min_w(px(120.))
            .flex_shrink(1.)
            .pl(px(2.))
            .pr(px(8.))
            .rounded(px(7.))
            .border_1()
            .border_color(frame)
            .bg(t.well)
            .child(crate::motion::tick(moving))
            .child(
                div()
                    .flex_1()
                    .child(Input::new(input).appearance(false).text_size(px(ty::SM))),
            )
            .child(
                div()
                    .px(px(5.))
                    .rounded(px(4.))
                    .bg(t.sel)
                    .mono_face()
                    .text_size(px(ty::XS))
                    .line_height(px(ty::LH_15))
                    .font_weight(ty::SEMIBOLD)
                    .text_color(t.dim)
                    .child(s(&chip_of("Filter"))),
            ),
    )
}

/// The keys bar under the list: each chip from the action table, so none names a key nothing binds.
pub(super) fn keys(t: &Tokens) -> impl IntoElement {
    let keys = vec![
        (
            format!(
                "{}{}",
                chip_of("Container above"),
                chip_of("Container below")
            ),
            "move",
        ),
        (chip_of("Start or stop"), "start / stop"),
        (chip_of("Sleep now"), "sleep"),
        (chip_of("Open the container"), "open"),
        (chip_of("Its logs"), "logs"),
        (chip_of("Copy the address"), "copy address"),
        (chip_of("Filter"), "filter"),
    ];
    keys_bar(
        t,
        &keys,
        "a sleeping container's switch stays on: asleep is not off",
    )
}

/// The keys bar under a shared container's page: those its state offers.
pub(super) fn shared_keys(t: &Tokens, verbs: &[SharedAct]) -> impl IntoElement {
    let mut keys = vec![(chip_of("Close"), "up"), (chip_of("Its logs"), "logs")];
    if verbs.contains(&SharedAct::Sleep) {
        keys.push((chip_of("Sleep now"), "sleep"));
    }
    if verbs.contains(&SharedAct::Restart) {
        keys.push((chip_of("Restart it"), "restart"));
    }
    keys_bar(t, &keys, "")
}

/// The keys bar under a container's page: the way back, and its sleep when it is offered. A doze stack's that Turn on
/// brings back (`turns_on`: off, or stopped) is not said to wake on a connection.
pub(super) fn page_keys(t: &Tokens, sleeps: bool, turns_on: bool, shell: bool) -> impl IntoElement {
    // On the Shell tab the terminal takes Escape and every bare key: only the ⌘ keys are the app's.
    if shell {
        let keys = [
            (chip_of("Back"), "back"),
            (chip_of("Copy"), "copy"),
            (chip_of("Paste"), "paste"),
            (chip_of("Clear"), "clear"),
        ];
        return keys_bar(t, &keys, "every other key goes to the shell");
    }
    let mut keys = vec![(chip_of("Close"), "back")];
    if sleeps {
        keys.push((chip_of("Sleep now"), "sleep now"));
    }
    let note = if turns_on {
        "off is its stack's: nothing wakes it until it is turned on"
    } else {
        "asleep is not off: a connection wakes it"
    };
    keys_bar(t, &keys, note)
}
