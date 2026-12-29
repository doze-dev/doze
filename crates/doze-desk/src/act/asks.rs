//! The questions that are not about one service's verb: a whole stack going down, a stack removed from doze, a
//! module's action that takes input or deletes data, and the empty folder's "Add one thing" (Go `stopDialog`,
//! `forgetDialog`, `ActionDialog`, `EmptyOf`'s `Add`).

use doze_display as words;

use super::dialog::{Button, Dialog, Mark, Span, data_kept, ends, first_start_cut, kv};
use crate::page::console::Action;
use crate::view::StackView;

fn stack_name(st: &StackView, none: &str) -> String {
    if st.name.is_empty() {
        none.to_owned()
    } else {
        st.name.clone()
    }
}

/// The question before a whole stack goes down: asked only when something in it is in use, or in its first start.
pub fn stop_dialog(st: &StackView) -> Dialog {
    let name = stack_name(st, "the stack");
    let mut d = Dialog {
        kind: "down".into(),
        title: format!("Stop {name}?"),
        stack: true,
        ..Dialog::default()
    };
    let snap = st.words();
    let t = words::tally(&snap.instances);
    let first = in_first_start(&snap);
    if t.conns == 0 && first.is_empty() {
        return d;
    }
    let up = t.awake + t.dozing + t.waking;
    d.needed = true;
    if t.conns > 0 {
        d.sentence = vec![
            Span::strong(format!(
                "{} client connection{}",
                t.conns,
                words::plural(t.conns)
            )),
            Span::plain(" are open to it, and "),
        ];
    }
    d.sentence.extend([
        Span::strong(format!("{up} service{}", words::plural(up as u64))),
        Span::plain(" are up."),
    ]);
    d.rows = vec![
        ends(
            "Every service stops and every connection drops. Nothing wakes until the stack is up again; Up as last time brings back this set.",
        ),
        data_kept(),
    ];
    if !first.is_empty() {
        d.rows.insert(0, first_start_cut(&names_of(&first)));
    }
    d.buttons = vec![
        Button::run(format!("Stop {name}"), "down", &[]).primary(true),
        Button::cancel(),
    ];
    d.foot = vec!["From a script: doze down".into()];
    d
}

fn in_first_start(snap: &words::Snapshot) -> Vec<String> {
    let all = snap.instances.iter().filter(|v| words::in_first_start(v));
    all.map(|v| v.name.clone()).collect()
}

fn names_of(all: &[String]) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

/// The question before a whole stack is restarted: asked only when that cuts a first start.
pub fn restart_stack_dialog(st: &StackView) -> Dialog {
    let name = stack_name(st, "the stack");
    let first = in_first_start(&st.words());
    let mut d = Dialog {
        kind: "restart".into(),
        title: format!("Restart {name}?"),
        stack: true,
        ..Dialog::default()
    };
    if first.is_empty() {
        return d;
    }
    d.needed = true;
    d.rows = vec![
        first_start_cut(&names_of(&first)),
        kv("Instead", "Wait until it is ready, then restart."),
        data_kept(),
    ];
    d.buttons = vec![
        Button::run(format!("Restart {name}"), "restart", &[]),
        Button::cancel().primary(true),
    ];
    d.default = 1;
    d
}

/// The question before a stack is ended without waiting for it, a daemon that hangs too. Always asked.
pub fn stop_now_dialog(st: &StackView) -> Dialog {
    let name = stack_name(st, "the stack");
    Dialog {
        kind: "down".into(),
        title: format!("Stop {name} without waiting?"),
        stack: true,
        needed: true,
        danger: true,
        rows: vec![
            ends(
                "Each service has a short time to save. What has not stopped by then is killed, and so is doze's own process for this stack if it does not answer.",
            ),
            kv(
                "Data",
                "Nothing is deleted. What was not saved by then may be lost.",
            )
            .marked(Mark::Ends),
        ],
        buttons: vec![
            Button {
                danger: true,
                ..Button::run("Stop it now", "down-now", &[])
            },
            Button::cancel(),
        ],
        default: 1,
        foot: vec!["From a script: doze down --now".into()],
        ..Dialog::default()
    }
}

/// The question before a stack is removed from doze, running or not: its services stop, its files stay. Always asked.
pub fn forget_dialog(st: &StackView) -> Dialog {
    let name = stack_name(st, "this stack");
    let what = if st.running {
        concat!(
            "Its services stop, then doze stops listing it: on Home, as a tab and in the ",
            crate::menu_bar!(),
            "."
        )
    } else {
        concat!(
            "doze stops listing it: on Home, as a tab and in the ",
            crate::menu_bar!(),
            "."
        )
    };
    Dialog {
        kind: "remove".into(),
        title: format!("Remove {name} from doze?"),
        stack: true,
        needed: true,
        rows: vec![
            kv("What happens", what).marked(if st.running {
                Mark::Ends
            } else {
                Mark::None
            }),
            kv(
                "Files",
                "Kept: the folder, its doze.hcl and its data stay on disk. Open the folder again (⌘O, or drop it on the window) to bring it back, data and all.",
            )
            .marked(Mark::Kept),
        ],
        buttons: vec![
            Button::run(format!("Remove {name}"), "remove", &[]).primary(true),
            Button::cancel(),
        ],
        default: 1,
        ..Dialog::default()
    }
}

/// The confirmation for a module's action on `name`: input when it takes some, a question when it deletes something;
/// `needed` is false when it should just run (Go `ActionDialog`).
pub fn action_dialog(name: &str, a: &Action) -> Dialog {
    let mut d = Dialog {
        kind: "action".into(),
        needed: a.asks(),
        title: a.label.clone(),
        instance: name.to_owned(),
        action: true,
        ..Dialog::default()
    };
    if !a.resource.is_empty() {
        d.sentence = vec![
            Span::plain("for "),
            Span {
                text: a.resource.clone(),
                strong: true,
                mono: true,
            },
            Span::plain(format!(" · {name}")),
        ];
    }
    let mut b = Button::run(a.label.clone(), &a.id, &[a.resource.as_str()]).primary(true);
    if !a.hint.is_empty() {
        d.input = true;
        d.hint.clone_from(&a.hint);
        "Do it".clone_into(&mut b.label);
    } else if a.destructive {
        d.danger = true;
        d.title = format!("{}?", a.label);
        d.rows = vec![kv("", "This deletes data and cannot be undone.")];
        (b.primary, b.danger) = (false, true);
    }
    d.buttons = vec![b, Button::cancel()];
    d
}
