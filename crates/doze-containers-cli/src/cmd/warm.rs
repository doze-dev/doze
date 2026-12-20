//! `engine warm`: how long the VM stays up after its last container stops, said or set (`engine.warm`). The engine
//! keeps it; setting it wakes nothing.

use super::Run;
use crate::out::{Done, Outcome};
use crate::place::{Conn, Place};
use crate::render::socket::Changed;
use doze_containers_client::control::Op;
use doze_containers_view::Line;
use doze_containers_view::machine::{self, WARM_NEVER, WARM_SOONER};
use doze_containers_view::problem::{Problem, codes};
use serde_json::json;

pub(crate) fn run(x: &mut Run<'_, '_>, typed: Option<&str>) -> Outcome {
    let set = match typed {
        Some(text) => Some(machine::warm_typed(text).ok_or_else(|| wrong(x, text))?),
        None => None,
    };
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let secs = match set {
        Some(secs) => {
            let answer = conn.call(Op::EngineWarm { secs })?;
            super::power::engine_of(answer, "engine.warm")?.warm_secs
        }
        None => conn.status()?.warm_secs,
    };
    let word = machine::warm_word(secs).to_lowercase();
    let (said, note) = match secs {
        None => ("the engine stays warm always".to_owned(), Some(WARM_NEVER)),
        Some(0) => (
            "the engine sleeps as soon as its last container stops".to_owned(),
            None,
        ),
        Some(_) => (
            format!("the engine stays warm {word} after its last container stops"),
            Some(WARM_SOONER),
        ),
    };
    let fields = json!({"warmSecs": secs});
    // A tick only for what was done.
    let (first, indent) = match set {
        Some(_) => (Line::new().good("✓").text(format!("  {said}")), "   "),
        None => (Line::of(said), ""),
    };
    let mut lines = vec![first];
    lines.extend(note.map(|n| Line::of(format!("{indent}{n}"))));
    let shown = Changed {
        kind: "EngineWarm",
        said: lines,
        shown: None,
        fields,
    };
    Ok(Done::ok(shown))
}

fn wrong(x: &Run<'_, '_>, text: &str) -> Problem {
    let what = format!("`{text}` is not a time the engine can stay warm");
    Problem::new(codes::USAGE, what).fix(x.inv.cmd("engine warm 30m   (or 5m, 1h, off, always)"))
}
