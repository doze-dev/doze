//! Where a module's one-way frames go. A log record about an instance whose start is being written goes into that
//! run's log, as a line doze writes (`s:module`), so `doze logs` and the app show it beside the process's own output;
//! any other record goes to the daemon's log, as do a download's progress (its first word, which `doze up` relays) and
//! the old health event (superseded at protocol minor 6 by the instance's own report; nothing sends it).
//!
//! Until this was wired the host was given no sink, and every record and event a module sent was dropped.

use doze_module_host::{Notice, Notices};
use doze_module_proto::msg::console::{Event, LogRecord};
use std::sync::{Arc, OnceLock};

/// The stream a module's line is written on in an instance's run.
pub const STREAM: &str = "s:module";

/// Where a line for the daemon's own log goes (its stderr, in the daemon).
pub(crate) type Say = Arc<dyn Fn(&str) + Send + Sync>;

/// The sink the module host is given. `engine` is set once the stack's engine exists; a notice before then goes to
/// the daemon's log.
pub(crate) fn sink(engine: Arc<OnceLock<doze_engine::Engine>>, say: Say) -> Notices {
    Arc::new(move |module: &str, n: Notice| match n {
        Notice::Log(r) => log(engine.get(), &say, module, &r),
        Notice::Event(e) => event(&say, module, &e),
    })
}

/// The daemon's log, as every other daemon line is written there.
pub(crate) fn stderr() -> Say {
    Arc::new(|line: &str| crate::say::line(format_args!("{line}")))
}

fn log(engine: Option<&doze_engine::Engine>, say: &Say, module: &str, r: &LogRecord) {
    let run = r
        .instance
        .as_deref()
        .zip(engine)
        .and_then(|(i, e)| e.logs().live(i))
        .filter(|run| !run.is_closed());
    if let Some(run) = run {
        run.line(STREAM, &r.message);
        return;
    }
    let about = r
        .instance
        .as_deref()
        .map_or_else(String::new, |i| format!(" ({i})"));
    say(&format!(
        "doze daemon: {module}{about}: {}{}",
        level(r.level),
        r.message
    ));
}

/// The word before a record's message: none for information.
fn level(n: u8) -> &'static str {
    match n {
        0 => "error: ",
        1 => "warning: ",
        _ => "",
    }
}

fn event(say: &Say, module: &str, e: &Event) {
    match e {
        // Said once, as the call begins: the words are what `doze up` relays ("downloading …").
        Event::Progress { done: 0, what, .. } if !what.is_empty() => {
            say(&format!("doze: {module}: {what}"));
        }
        Event::Progress { .. } => {}
        Event::Health {
            instance,
            healthy,
            detail,
        } => {
            let word = if *healthy { "well" } else { "unwell" };
            let detail = if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            };
            say(&format!(
                "doze daemon: {module} says {instance} is {word}{detail}"
            ));
        }
    }
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;
