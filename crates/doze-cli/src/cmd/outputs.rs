//! `doze output [name] [--raw]`: the stack's `output` blocks, as the daemon's config evaluated them (an output may read
//! what a module answers, which only the daemon knows; the CLI loads offline). A sensitive output is shown as
//! `<sensitive>` in the list, and its value only when it is asked for by name or with `--raw`, as Terraform does.
//! The daemon is started when it is down (as `doze env` starts it); nothing wakes.

use crate::cli::args::Output;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::stack;
use crate::view::View;
use doze_control::{Op, OutputView, Request};
use serde::{Serialize, Serializer};

/// What a sensitive value is shown as, where it is not asked for.
pub(crate) const HIDDEN: &str = "<sensitive>";

/// One output as printed: `value` is `None` where it is hidden.
#[derive(Debug, Serialize)]
pub struct Row {
    pub name: String,
    pub value: Option<String>,
    pub sensitive: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Why there is no value: another program answers at the address in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unreachable: String,
}

/// What `doze output` prints.
#[derive(Debug)]
pub struct Listing {
    pub rows: Vec<Row>,
    /// One output was asked for: it prints as its bare value.
    named: bool,
}

impl Listing {
    /// The outputs `asked` for (none: every one). A name given is asked for, so its value shows; in a list a sensitive
    /// value shows only with `raw`.
    pub fn of(all: &[OutputView], asked: Option<&str>, raw: bool) -> Option<Listing> {
        let named = asked.is_some();
        let rows: Vec<Row> = all
            .iter()
            .filter(|o| asked.is_none_or(|n| o.name == n))
            .map(|o| Row {
                name: o.name.clone(),
                value: (!o.sensitive || named || raw)
                    .then(|| o.value.clone())
                    .filter(|_| o.unreachable.is_empty()),
                unreachable: o.unreachable.clone(),
                sensitive: o.sensitive,
                description: o.description.clone(),
            })
            .collect();
        (!named || !rows.is_empty()).then_some(Listing { rows, named })
    }

    pub(crate) fn human(&self, p: Paint) -> String {
        if self.named {
            let v = self.rows.first().and_then(|r| r.value.as_deref());
            return format!("{}\n", v.unwrap_or_default());
        }
        let width = self.rows.iter().map(|r| r.name.len()).max().unwrap_or(0);
        let mut out = String::new();
        for r in &self.rows {
            let value = match &r.value {
                Some(v) => v.clone(),
                None if !r.unreachable.is_empty() => {
                    p.fail(&format!("<{}>", r.unreachable)).into_owned()
                }
                None => p.dim(HIDDEN).into_owned(),
            };
            out.push_str(&format!("{:<width$} = {value}\n", r.name));
        }
        out
    }
}

impl Serialize for Listing {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match (self.named, self.rows.first()) {
            (true, Some(row)) => row.serialize(s),
            _ => self.rows.serialize(s),
        }
    }
}

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Output) -> Outcome {
    let (_, _, conn) = crate::cmd::env::opened(ctx, mode, &[], "doze output")?;
    let all = match conn.call(Request::op(Op::Outputs)) {
        Ok(r) => r.outputs,
        Err(doze_control::Error::Daemon { message, .. }) if message.starts_with("unknown op") => {
            return Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                "this stack's daemon is older than doze output",
            )
            .fix(doze_control::skew::RESTART));
        }
        Err(e) => return Err(stack::daemon_error(&e, None)),
    };
    let Some(listing) = Listing::of(&all, a.name.as_deref(), a.raw) else {
        let names: Vec<String> = all.iter().map(|o| o.name.clone()).collect();
        return Err(missing(a.name.as_deref().unwrap_or_default(), &names));
    };
    let away = listing.rows.iter().find(|r| !r.unreachable.is_empty());
    if let Some(r) = away.filter(|_| a.name.is_some() || a.raw) {
        let what = format!("{} has no value now: {}", r.name, r.unreachable);
        return Err(Diagnostic::new(ids::DAEMON_REFUSED, what).fix(doze_daemon::reopen::FIX));
    }
    if listing.rows.is_empty() && !mode.json {
        let _ = writeln!(
            ctx.err,
            "{}",
            mode.err().dim("this stack declares no outputs")
        );
    }
    Ok(Done::ok(View::Outputs(listing)))
}

fn missing(name: &str, declared: &[String]) -> Diagnostic {
    let d = Diagnostic::new(
        ids::NO_SUCH_OUTPUT,
        format!("the stack has no output called {name:?}"),
    );
    let d = match crate::suggest::nearest(name, declared) {
        Some(near) => d.note(format!("did you mean {near:?}?")),
        None => d,
    };
    if declared.is_empty() {
        d.note("it declares none")
            .fix("write an output \"name\" { value = … } block in doze.hcl")
    } else {
        d.note(format!("it has {}", declared.join(", ")))
            .fix("doze output")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(name: &str, value: &str, sensitive: bool) -> OutputView {
        OutputView {
            name: name.into(),
            value: value.into(),
            sensitive,
            ..OutputView::default()
        }
    }

    fn all() -> Vec<OutputView> {
        vec![
            out("url", "http://x", false),
            out("token", "t0ps3cret", true),
        ]
    }

    #[test]
    fn a_list_hides_a_sensitive_value() {
        let l = Listing::of(&all(), None, false).unwrap();
        let text = l.human(Paint::new(false));
        assert!(text.contains("<sensitive>"), "{text}");
        assert!(!text.contains("t0ps3cret"), "{text}");
        let json = serde_json::to_string(&l).unwrap();
        assert!(!json.contains("t0ps3cret"), "{json}");
        assert!(json.contains(r#""value":null"#), "{json}");
    }

    #[test]
    fn one_with_an_address_that_another_program_has_says_so_in_place_of_a_value() {
        let held = "127.0.0.1:5432 is held by notes's db";
        let mut o = out("db", "", false);
        o.unreachable = held.into();
        let l = Listing::of(&[o], None, false).unwrap();
        assert_eq!(l.human(Paint::new(false)), format!("db = <{held}>\n"));
        assert!(
            serde_json::to_string(&l)
                .unwrap()
                .contains(r#""value":null"#)
        );
    }

    #[test]
    fn a_name_or_raw_shows_it() {
        let by_name = Listing::of(&all(), Some("token"), false).unwrap();
        assert_eq!(by_name.human(Paint::new(false)), "t0ps3cret\n");
        assert!(
            serde_json::to_string(&by_name)
                .unwrap()
                .contains("t0ps3cret")
        );
        let raw = Listing::of(&all(), None, true).unwrap();
        assert!(raw.human(Paint::new(false)).contains("t0ps3cret"));
    }

    #[test]
    fn a_name_that_is_not_declared_is_none() {
        assert!(Listing::of(&all(), Some("nope"), false).is_none());
    }
}
