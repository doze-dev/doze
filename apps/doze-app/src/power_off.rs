//! macOS powers off, restarts or logs out: the app has it wait while what doze runs stops, says so in one small window,
//! and lets it go on ([`doze_desk::power_off`] decides what, in what order and for how long). Nobody is asked anything, and
//! an ordinary Quit does not come here: it leaves the stacks running.

use std::time::{Duration, Instant};

use doze_desk::power_off::{LIMIT, LOOK_EVERY, MOST_LINES, Notice, Now, Patient, Real, Turns};
use gpui::{
    App, AppContext as _, AsyncApp, Bounds, Context, Global, IntoElement, ParentElement as _,
    Render, Styled as _, Task, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    px, size,
};

use crate::app::State;
use crate::aside::Aside as _;
use crate::outward::Probe as _;
use crate::theme::{self, ty};
use crate::widgets::UI_FAMILY;

/// The window: the title, the lines it may have, the foot, and what is around them.
const WIDTH: f32 = 440.;
const HEIGHT: f32 = 2. * PAD + 3. * ty::LH + 2. * GAP + (MOST_LINES as f32 - 1.) * ty::LH;
const PAD: f32 = 20.;
const GAP: f32 = 10.;

/// Has the system wait, from now on.
pub(crate) fn listen(cx: &mut App) {
    cx.on_power_off(begin);
}

/// How much later than its limit the system goes on whatever became of the looks: well within what macOS waits.
const LATE: Duration = Duration::from_secs(1);

/// One time that the system waits. Its looks and its limit end with it: somebody may stop a logout, and what is left of
/// that one must not let the next go on before the stacks have stopped.
#[derive(Default)]
struct Attempt {
    /// Which it is, for the looks that are over: only the one there is now lets the system go on.
    number: u64,
    under_way: Vec<Task<()>>,
}

impl Global for Attempt {}

/// The attempt `number` is over: the system goes on, unless it waits for another one by now.
fn over(number: u64, cx: &mut App) {
    if cx.default_global::<Attempt>().number == number {
        // Its limit counts for nothing any more. Its looks end by themselves: they may be what calls this.
        let done = std::mem::take(&mut cx.default_global::<Attempt>().under_way);
        cx.spawn(async move |_: &mut AsyncApp| drop(done)).detach();
        cx.let_power_off();
    }
}

/// Lets the system go on after `limit`, on a timer that waits for nothing else.
fn goes_on(limit: Duration, number: u64, cx: &mut App) -> Task<()> {
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(limit).await;
        eprintln!("doze-app: the system powers off: it has waited {limit:?}");
        cx.update(|cx| over(number, cx));
    })
}

fn begin(cx: &mut App) {
    let Some((hub, facts)) = cx
        .try_global::<State>()
        .map(|s| (s.hub.clone(), s.facts.clone()))
    else {
        cx.let_power_off();
        return;
    };
    let cli = crate::act::ensure(&hub, &facts, cx).read(cx).cli.clone();
    let machine = Patient::new(Real::new(hub, cli));
    let now = cx.default_global::<Attempt>();
    now.number += 1;
    // Whatever is left of the one before ends here.
    now.under_way.clear();
    let number = now.number;
    let limit = goes_on(LIMIT + LATE, number, cx);
    let looks = looks(machine, number, cx);
    cx.global_mut::<Attempt>().under_way = vec![limit, looks];
}

/// Looks at what still runs until it has stopped or its time is up, and says so on the screen meanwhile.
fn looks(machine: Patient<Real>, number: u64, cx: &mut App) -> Task<()> {
    let began = Instant::now();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut seen = (machine, None::<Turns>);
        let mut shown = None;
        loop {
            // It asks files and processes: not on the main thread.
            let look = cx.background_executor().aside(move || {
                let (machine, turns) = seen;
                let mut turns = turns.unwrap_or_else(|| Turns::of(&machine));
                let since = began.elapsed();
                let now = turns.look(since, &machine);
                let notice = match &now {
                    Now::Waits(parts) => Some(Notice::of(parts, since, &machine)),
                    Now::Over(_) => None,
                };
                ((machine, Some(turns)), now, notice)
            });
            let (again, now, notice) = look.await;
            seen = again;
            if let Now::Over(left) = &now {
                let secs = began.elapsed().as_secs_f32();
                eprintln!(
                    "doze-app: the system powers off; stopped in {secs:.1} s, left: {left:?}"
                );
                cx.update(|cx| over(number, cx));
                return;
            }
            if let Some(notice) = notice {
                show(notice, &mut shown, cx).await;
            }
            cx.background_executor().timer(LOOK_EVERY).await;
        }
    })
}

/// What it waits for, on the screen.
struct Waiting(Notice);

/// Shows `notice`, in the window there is or in a new one.
async fn show(notice: Notice, shown: &mut Option<WindowHandle<Waiting>>, cx: &mut AsyncApp) {
    if let Some(h) = shown {
        let _ = h.update(cx, |w, _, cx| {
            if w.0 != notice {
                w.0 = notice;
                cx.notify();
            }
        });
        return;
    }
    let made = cx.update(|cx| {
        crate::app::boot_ui(cx, crate::prefs::theme());
        let options = options(cx);
        cx.open_window(options, |_, cx| cx.new(|_| Waiting(notice)))
    });
    *shown = made.await.ok();
}

/// Over everything else, as the app may be behind others, and without the keyboard.
fn options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(WIDTH), px(HEIGHT)),
            cx,
        ))),
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: true,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

impl Render for Waiting {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "fixtures")]
        crate::driver::frame();
        let t = theme::tokens(cx);
        let Notice { title, lines, foot } = self.0.clone();
        let words = lines.join(" | ");
        let line = |l: String| div().truncate().child(l);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(PAD))
            .bg(t.panel)
            .border_1()
            .border_color(t.line2)
            .font_family(UI_FAMILY)
            .text_size(px(ty::BASE))
            .line_height(px(ty::LH))
            .text_color(t.text)
            .child(
                div()
                    .font_weight(ty::HEADING)
                    .text_size(px(ty::MD))
                    .text_color(t.bright)
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .children(lines.into_iter().map(line))
                    .probe("power-off", words),
            )
            .child(div().text_color(t.dim).child(foot))
    }
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use gpui::{Task, TestAppContext};

    use super::*;

    /// Somebody stopped the logout, and began another: the first one's limit must not let the second go on.
    #[gpui::test]
    fn the_limit_of_an_attempt_that_is_over_lets_no_other_go_on(cx: &mut TestAppContext) {
        let left = |cx: &mut TestAppContext| {
            cx.update(|cx| cx.default_global::<Attempt>().under_way.len())
        };
        let limit = Duration::from_secs(41);
        let (first, second) = cx.update(|cx| {
            let now = cx.default_global::<Attempt>();
            (now.number, now.under_way) = (2, vec![Task::ready(())]);
            (goes_on(limit, 1, cx), goes_on(2 * limit, 2, cx))
        });
        cx.executor().advance_clock(limit);
        cx.run_until_parked();
        assert_eq!(left(cx), 1, "the second still waits");
        cx.executor().advance_clock(limit);
        cx.run_until_parked();
        assert_eq!(left(cx), 0, "its own limit ends it");
        drop((first, second));
    }
}
