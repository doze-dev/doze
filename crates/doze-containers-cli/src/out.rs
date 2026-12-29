//! The output contract, the doze CLI's: stdout carries what a command produced; stderr carries questions, notes and
//! errors. `-o json` is `doze/v2`: the result alone on stdout as one document (NDJSON for streams), an error as a
//! document on stderr. `-q` prints nothing on stdout, but for the ids of what a
//! command lists or made ([`Render::ids`]). Colour only on a terminal, never under `NO_COLOR`.
//!
//! v2's field rules: camelCase, units in the name (`Bytes`, `Ms`), times as RFC 3339 UTC strings, absent rather than
//! `null`, keys sorted when printed, and `schema` and `kind` on every top-level document.
#![cfg_attr(not(unix), allow(dead_code))]

use crate::args::Output;
use crate::paint::Paint;
use crate::{Globals, Io};
use doze_containers_view::Problem;
use serde_json::{Map, Value};

/// The contract's name, on every top-level document.
pub(crate) const SCHEMA: &str = "doze/v2";

/// How this run prints.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mode {
    /// `-o json`.
    pub v2: bool,
    pub quiet: bool,
    pub yes: bool,
    pub color_out: bool,
    pub color_err: bool,
    /// Standard output's width, when it is a terminal and the output is for a person.
    pub columns: Option<usize>,
}

impl Mode {
    pub(crate) fn new(output: Option<Output>, g: &Globals, io: &Io<'_>) -> Mode {
        let color = |terminal: bool| {
            terminal
                && !g.no_color
                && io.var("NO_COLOR").is_none()
                && io.var("TERM").as_deref() != Some("dumb")
        };
        Mode {
            v2: output == Some(Output::Json),
            quiet: g.quiet,
            yes: g.yes || io.var("DOZE_YES").as_deref() == Some("1"),
            color_out: output != Some(Output::Plain) && color(io.term.stdout),
            columns: (output != Some(Output::Plain) && io.term.stdout)
                .then(|| io.host.terminal_size())
                .flatten()
                .map(|(cols, _)| usize::from(cols))
                .filter(|cols| *cols > 0),
            color_err: color(io.term.stderr),
        }
    }

    pub(crate) fn out(&self) -> Paint {
        Paint::new(self.color_out).fitted(self.columns)
    }

    pub(crate) fn err(&self) -> Paint {
        Paint::new(self.color_err).fitted(self.columns.filter(|_| self.color_err))
    }
}

/// One result, drawn for a person or as a `doze/v2` document.
pub(crate) trait Render {
    /// stdout for a person (`p` says whether it takes colour).
    fn human(&self, p: Paint) -> String;
    /// What table mode adds on stderr after the result: a list's summary line, one `Next:` hint. Never in `-o json`.
    fn notes(&self, _p: Paint) -> String {
        String::new()
    }
    /// What `-q` prints, a line each: the ids of a list or of what was made, for another command to take.
    fn ids(&self) -> Vec<String> {
        Vec::new()
    }
    /// The `doze/v2` document.
    fn doc(&self) -> Value;
}

/// An id as short as Docker shows it, which every command takes.
pub(crate) fn short_id(id: &str) -> String {
    let id = id.strip_prefix("sha256:").unwrap_or(id);
    id.chars().take(12).collect()
}

/// A command's result.
pub(crate) enum View {
    /// Already written as it happened (`logs -f`, `status -w`): nothing more.
    Streamed,
    /// Drawn by its [`Render`].
    Result(Box<dyn Render>),
    /// Already written, and the process ends with this code: a container's or a command's own (`run`, `exec`).
    Exited(u8),
}

impl View {
    pub(crate) fn of(r: impl Render + 'static) -> View {
        View::Result(Box::new(r))
    }
}

/// What a command produced, and what kept it from being the whole answer when something did.
pub(crate) struct Done {
    pub view: View,
    pub problem: Option<Problem>,
}

impl Done {
    pub(crate) fn ok(r: impl Render + 'static) -> Done {
        Done {
            view: View::of(r),
            problem: None,
        }
    }
}

/// A command's outcome: a result (perhaps with a problem), or only a problem.
pub(crate) type Outcome = Result<Done, Problem>;

/// `v` as a top-level document of `kind`: its fields, with `schema` and `kind`.
pub(crate) fn doc(kind: &str, v: Value) -> Value {
    let mut map = match v {
        Value::Object(m) => m,
        other => {
            let mut only = Map::new();
            only.insert("value".into(), other);
            only
        }
    };
    map.insert("schema".into(), SCHEMA.into());
    map.insert("kind".into(), kind.into());
    Value::Object(map)
}

/// A list: `{"schema":"doze/v2","kind":"List","items":[…]}`; items carry their own `kind` only.
pub(crate) fn list(items: Vec<Value>) -> Value {
    let items = items
        .into_iter()
        .map(|mut i| {
            if let Value::Object(m) = &mut i {
                m.remove("schema");
            }
            i
        })
        .collect();
    serde_json::json!({"schema": SCHEMA, "kind": "List", "items": Value::Array(items)})
}

/// An object without the fields that are `null`: absent rather than `null`.
pub(crate) fn object(fields: Value) -> Value {
    match fields {
        Value::Object(mut m) => {
            m.retain(|_, v| !v.is_null());
            Value::Object(m)
        }
        other => other,
    }
}

/// The error document as printed, for a front door that refuses a command line before [`crate::run`] sees it.
#[must_use]
pub fn error_document(p: &Problem) -> String {
    text(error(p), true)
}

/// The error document, for stderr.
pub(crate) fn error(p: &Problem) -> Value {
    let body = object(serde_json::json!({
        "code": p.code.kind,
        "message": p.message,
        "exit": p.code.exit,
        "id": p.code.id,
        "notes": if p.notes.is_empty() { Value::Null } else { p.notes.clone().into() },
        "fix": p.fix,
    }));
    serde_json::json!({"schema": SCHEMA, "kind": "Error", "error": body})
}

/// A document as printed: keys sorted, indented (`pretty`) or one line (NDJSON).
pub(crate) fn text(mut v: Value, pretty: bool) -> String {
    v.sort_all_objects();
    let s = if pretty {
        serde_json::to_string_pretty(&v)
    } else {
        serde_json::to_string(&v)
    };
    s.unwrap_or_default()
}

/// Milliseconds since the epoch as RFC 3339 UTC, to the second (`2026-12-04T09:12:44Z`).
pub(crate) fn rfc3339(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's `civil_from_days`, for dates from 1970 on).
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The lines a person reads of a problem, on stderr: `error[DZ0714]: …`, its notes, the fix. A problem that is an
/// answer (`nothing changed`) is said as it is; one that is "done, but not all of it" is a note (`!`).
pub(crate) fn problem(d: &Problem, p: Paint) -> String {
    if d.plain {
        // An answer with nothing to say (doctor's verdict line said it) is only its exit code.
        return if d.message.is_empty() {
            String::new()
        } else {
            format!("  {}\n", d.message)
        };
    }
    let head = if d.code.partial() {
        p.warn("!").into_owned()
    } else {
        p.fail(&format!("error[{}]:", d.code.id)).into_owned()
    };
    let mut out = format!("{head} {}\n", p.bold(&d.message));
    for n in &d.notes {
        out.push_str(&format!("  {n}\n"));
    }
    if let Some(fix) = &d.fix {
        let mut lines = fix.lines();
        out.push_str(&format!(
            "  {} {}\n",
            p.dim("fix:"),
            p.cmd(lines.next().unwrap_or_default())
        ));
        for l in lines {
            out.push_str(&format!("       {}\n", p.cmd(l)));
        }
    }
    if !p.color {
        return out;
    }
    let bar = if d.code.partial() {
        p.warn("▌")
    } else {
        p.fail("▌")
    };
    out.lines()
        .map(|l| format!("{bar} {}\n", l.strip_prefix("  ").unwrap_or(l)))
        .collect()
}

/// Prints the outcome as the mode says and gives the exit code. Write errors are ignored: a reader that went away
/// (`| head`) is not a failure of the command.
pub(crate) fn finish(io: &mut Io<'_>, mode: &Mode, outcome: Outcome) -> u8 {
    let (view, problem_) = match outcome {
        Ok(d) => (Some(d.view), d.problem),
        Err(d) => (None, Some(d)),
    };
    let own = match &view {
        Some(View::Exited(code)) => *code,
        _ => 0,
    };
    let exit = problem_.as_ref().map_or(own, |p| p.code.exit);
    if mode.v2 {
        if let Some(View::Result(r)) = &view {
            let _ = writeln!(io.out, "{}", text(r.doc(), true));
        }
        let _ = io.out.flush();
        if let Some(d) = &problem_ {
            let _ = writeln!(io.err, "{}", text(error(d), true));
        }
        return exit;
    }
    if let (Some(View::Result(r)), true) = (&view, mode.quiet) {
        for id in r.ids() {
            let _ = writeln!(io.out, "{id}");
        }
    }
    if let (Some(View::Result(r)), false) = (&view, mode.quiet) {
        let _ = write!(io.out, "{}", r.human(mode.out()));
        // The result first, then what is said about it: stdout is buffered, stderr is not.
        let _ = io.out.flush();
        let _ = write!(io.err, "{}", r.notes(mode.err()));
    }
    let _ = io.out.flush();
    if let Some(d) = &problem_ {
        let _ = write!(io.err, "{}", problem(d, mode.err()));
    }
    exit
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_containers_view::problem::codes;

    #[test]
    fn times_are_rfc_3339_to_the_second() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_764_840_764_210), "2025-12-04T09:32:44Z");
        assert_eq!(rfc3339(1_796_374_800_000), "2026-12-04T09:00:00Z");
        assert_eq!(rfc3339(951_782_400_000), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn a_document_carries_schema_and_kind_and_a_list_its_items_without_schema() {
        let d = doc("Engine", serde_json::json!({"state": "asleep"}));
        assert_eq!(d["schema"], "doze/v2");
        assert_eq!(d["kind"], "Engine");
        let l = list(vec![d]);
        assert!(l["items"][0].get("schema").is_none());
        assert_eq!(
            text(l, false),
            r#"{"items":[{"kind":"Engine","state":"asleep"}],"kind":"List","schema":"doze/v2"}"#
        );
        assert_eq!(
            text(object(serde_json::json!({"a": 1, "b": null})), false),
            r#"{"a":1}"#
        );
    }

    #[test]
    fn a_problem_is_an_error_with_its_fix_or_an_answer_said_plainly() {
        let p = Paint::new(false);
        let d = Problem::new(codes::SOCKET_HELD, "held")
            .note("why")
            .fix("quit it first, or:\neval \"$(dzc shell-init)\"");
        assert_eq!(
            problem(&d, p),
            "error[DZ0412]: held\n  why\n  fix: quit it first, or:\n       eval \"$(dzc shell-init)\"\n"
        );
        assert_eq!(
            problem(&Problem::declined("nothing changed"), p),
            "  nothing changed\n"
        );
        assert!(
            problem(&Problem::new(codes::NOT_ALL_CHECKED, "2 of 3"), p).starts_with("! 2 of 3")
        );
        let e = error(&d);
        assert_eq!(e["error"]["code"], "machine");
        assert_eq!(e["error"]["id"], "DZ0412");
        assert_eq!(e["error"]["exit"], 10);
    }
}
