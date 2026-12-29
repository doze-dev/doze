//! `doze logs [name…]` (Go cmd/doze/logs.go): the last lines of each service's newest run, oldest first; with several
//! services, merged by time with each line saying whose it is. Logs are kept on disk per run, so this works for a
//! service that is asleep or crashed, and with the daemon down (read from the files, [`doze_logstore`]). `-f` follows
//! as lines are written, until Ctrl-C; with `--json`, as NDJSON.
//!
//! What a service waits for before it prints anything is not in its log. While its image is on its way, or that of
//! something it needs, that is said with the lines, and on stderr by `-f`: a first start is most of the time that.

use crate::cli::args::Logs;
use crate::cmd::crashed::{self, Crashed};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::shared;
use crate::stack::{self, Stack};
use crate::stream::{self, Ended};
use crate::view::View;
use doze_control::{
    Connection, InstanceView, LogFrame, LogQuery, Stream, Subscription, Timestamp, Topic, words,
};
use doze_order::{Keyed, Order};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Logs) -> Outcome {
    let stack = Stack::find(ctx, mode)?;
    let conn = stack.read()?;
    let named = names(&stack, conn.as_ref(), &a.names)?;
    let names = &named.names;
    // `--since` is positive by its parser (`values::duration`).
    let since = match a.since {
        Some(d) => Some(ctx.now.checked_sub(d).unwrap_or(SystemTime::UNIX_EPOCH)),
        None => None,
    };
    let page = Page::of(ctx, names);
    if a.follow {
        if a.run != 0 {
            return Err(Diagnostic::new(
                ids::FLAGS_DISAGREE,
                "-f follows the newest run; it cannot be combined with --run",
            )
            .fix(format!("doze logs --run {} (no -f)", a.run)));
        }
        let conn = conn.ok_or_else(|| stack::down("doze logs -f"))?;
        let (own, theirs) = named.sources(&ctx.home, a.tail.map_or(0, i64::from))?;
        if !mode.quiet && !mode.json {
            for w in waiting(ctx, Some(&conn), names) {
                let _ = writeln!(ctx.err, "{}", mode.err().dim(&w.line()));
            }
        }
        return follow(ctx, mode, (&conn, own.as_ref(), theirs), since, &page);
    }
    let q = |instance: &str| LogQuery {
        instance: instance.to_owned(),
        run: a.run,
        tail: a.tail.map_or(0, i64::from),
        since: since.map_or_else(Timestamp::zero, Timestamp::from_system_time),
    };
    let mut lines: Vec<LogFrame> = Vec::new();
    for name in names {
        let got = match &conn {
            _ if named.shared.contains_key(name) => shared_lines(ctx, &named, name, &q(name)),
            Some(c) => c.logs(&q(name)).map_err(|e| stack::daemon_error(&e, None)),
            None => disk(&doze_logstore::dir_of(stack.key.dir()), &q(name)),
        };
        match got {
            Ok(mut l) => lines.append(&mut l),
            Err(d) if names.len() == 1 => return Err(d),
            Err(_) => {} // one service with no such run does not hide the others
        }
    }
    lines.order_by_key(|l| l.time.unix_nanos().unwrap_or(0));
    Ok(Done::ok(View::Logs(Report {
        lines,
        waiting: waiting(ctx, conn.as_ref(), names),
        crashed: match a.run {
            0 => {
                // The journal of a shared container is that of the daemon that runs it.
                let own = names.iter().filter(|n| !named.shared.contains_key(*n));
                crashed::before(&stack, &own.cloned().collect::<Vec<_>>(), &page.zone)
            }
            _ => Vec::new(),
        },
        alone: (names.len() == 1).then(|| names.join("")),
        page,
    })))
}

/// A service that prints nothing yet, for an image is still on its way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Waiting {
    instance: String,
    /// How far it is: `pulling postgres:18 · 2 of 6 layers, 643 MB in all`.
    image: String,
}

impl Waiting {
    fn line(&self) -> String {
        format!("{} waits for an image: {}", self.instance, self.image)
    }
}

/// Those of `names` that wait for an image, as the daemon says it now. One that waits for the image of something it
/// needs is said only when that is not among `names`.
fn waiting(ctx: &Ctx<'_>, conn: Option<&Connection>, names: &[String]) -> Vec<Waiting> {
    let Some(snap) = conn.and_then(|c| stack::snapshot(c).ok()) else {
        return Vec::new();
    };
    let mut views = snap.instances;
    shared::fold(&ctx.home, &mut views, true);
    waiting_in(&views, names)
}

fn waiting_in(views: &[InstanceView], names: &[String]) -> Vec<Waiting> {
    let snap = words::snapshot(std::time::Duration::ZERO, views);
    let of = |name: &str| {
        let v = snap.instances.iter().find(|v| v.name == name)?;
        let own = v.pulling.is_some();
        // One that sleeps waits for nothing, whatever is fetched for others.
        if !own && (names.len() > 1 || v.state != doze_display::State::Booting) {
            return None;
        }
        doze_display::waits_for_image(&snap, name).map(|p| p.said.clone())
    };
    let each = names.iter().filter_map(|n| {
        Some(Waiting {
            instance: n.clone(),
            image: of(n)?,
        })
    });
    each.collect()
}

/// The services whose lines are asked for.
#[derive(Debug, Default)]
struct Named {
    names: Vec<String>,
    /// Of these, each that is a shared container, and the name of that: its lines are with the daemon that runs it.
    shared: BTreeMap<String, String>,
}

impl Named {
    fn of(names: Vec<String>, views: &[InstanceView]) -> Named {
        let shared = views
            .iter()
            .filter(|v| !v.shared.is_empty() && names.contains(&v.name))
            .map(|v| (v.name.clone(), v.shared.clone()))
            .keyed();
        Named { names, shared }
    }

    /// What `-f` follows: the stack's own services (`None` when none of them is asked for: a subscription to no name
    /// is one to all), and the shared ones, where a daemon runs them.
    fn sources(
        &self,
        home: &Path,
        backlog: i64,
    ) -> Result<(Option<Subscription>, Option<Theirs>), Diagnostic> {
        let sub = |names: Vec<String>| {
            (!names.is_empty()).then(|| Subscription {
                names,
                backlog,
                ..Subscription::to(&[Topic::Logs])
            })
        };
        let is_own = |n: &&String| !self.shared.contains_key(*n);
        let own = sub(self.names.iter().filter(is_own).cloned().collect());
        let Some(asked) = sub(self.shared.values().cloned().collect()) else {
            return Ok((own, None));
        };
        let Some(conn) = shared::open(home, stack::READ_TIMEOUT)? else {
            return Ok((own, None));
        };
        let stream = conn
            .subscribe(&asked)
            .map_err(|e| stack::daemon_error(&e, None))?;
        let block = self.shared.iter().map(|(b, s)| (s.clone(), b.clone()));
        Ok((
            own,
            Some(Theirs {
                stream,
                block: block.keyed(),
            }),
        ))
    }
}

/// The lines of the shared containers, as they are written.
pub(crate) struct Theirs {
    stream: Stream,
    /// The block of this project that each of them is, by the shared container's name.
    block: BTreeMap<String, String>,
}

impl Theirs {
    /// The next line that is there now, under the block's name.
    fn next(&self) -> Option<LogFrame> {
        loop {
            let mut l = self.stream.frames().try_recv().ok()?.log;
            if let Some(l) = &mut l
                && let Some(b) = self.block.get(&l.instance)
            {
                l.instance.clone_from(b);
            }
            if l.is_some() {
                return l;
            }
        }
    }
}

/// The lines of the shared container that the block `name` is, under the block's name: from the daemon that runs it, or
/// from the files while it does not run.
fn shared_lines(
    ctx: &Ctx<'_>,
    named: &Named,
    name: &str,
    q: &LogQuery,
) -> Result<Vec<LogFrame>, Diagnostic> {
    let q = LogQuery {
        instance: named.shared.get(name).cloned().unwrap_or_default(),
        ..q.clone()
    };
    let mut lines = match shared::open(&ctx.home, stack::READ_TIMEOUT)? {
        Some(c) => c.logs(&q).map_err(|e| stack::daemon_error(&e, None)),
        None => disk(&shared::logs(&ctx.home), &q),
    }?;
    for l in &mut lines {
        name.clone_into(&mut l.instance);
    }
    Ok(lines)
}

/// The named services (checked against what the stack declares when doze runs it), or every one.
fn names(stack: &Stack, conn: Option<&Connection>, asked: &[String]) -> Result<Named, Diagnostic> {
    match conn {
        Some(c) => {
            let snap = stack::snapshot(c)?;
            let names = if asked.is_empty() {
                stack::declared(&snap).map(|v| v.name.clone()).collect()
            } else {
                stack::check_names(&snap, asked)?;
                asked.to_vec()
            };
            Ok(Named::of(names, &snap.instances))
        }
        // With doze down, the names doze.hcl declares (Go's `cfg.Instances`), checked against it.
        None => {
            let all = stack::check_offline(stack, asked)?;
            let names = if asked.is_empty() {
                all
            } else {
                asked.to_vec()
            };
            let cfg = stack.loader.shape(&stack.project)?;
            Ok(Named::of(names, &crate::cmd::declared::views(&cfg)))
        }
    }
}

/// The lines from the files, as the daemon would give them.
fn disk(dir: &Path, q: &LogQuery) -> Result<Vec<LogFrame>, Diagnostic> {
    let store = doze_logstore::Store::open(dir);
    let tail = usize::try_from(q.tail)
        .ok()
        .filter(|n| *n > 0)
        .unwrap_or(doze_logstore::BACKLOG);
    let lines = store.tail(&q.instance, q.run, tail).map_err(|e| {
        Diagnostic::new(ids::NO_SUCH_RUN, e.to_string()).fix(format!("doze logs {}", q.instance))
    })?;
    let since = q.since.unix_nanos().filter(|_| !q.since.is_zero());
    Ok(lines
        .into_iter()
        .filter_map(|l| {
            let time = Timestamp::parse(&l.stamp)?;
            let keep = since.is_none_or(|s| time.unix_nanos().is_some_and(|t| t >= s));
            keep.then(|| LogFrame {
                instance: l.instance,
                line: l.text,
                stream: l.stream,
                run: i64::from(l.run),
                time,
            })
        })
        .collect())
}

/// `logs -f`: the backlog and then every line as it is written, from one subscription so none falls between; those of
/// shared containers from one to the daemon that runs them. With no subscription of the stack's own its connection still
/// says when the stack stops.
pub(crate) fn follow(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (conn, sub, theirs): (&Connection, Option<&Subscription>, Option<Theirs>),
    since: Option<SystemTime>,
    page: &Page,
) -> Outcome {
    let s = conn
        .subscribe(sub.unwrap_or(&Subscription::to(&[Topic::Instances])))
        .map_err(|e| stack::daemon_error(&e, None))?;
    let host = ctx.host;
    let interrupt = host.watch_interrupt();
    let since = since.map(|t| Timestamp::from_system_time(t).unix_nanos().unwrap_or(0));
    let p = mode.out();
    let mut line = |l: LogFrame| {
        if since.is_some_and(|s| l.time.unix_nanos().unwrap_or(0) < s) || mode.quiet {
            return Ok(());
        }
        if mode.json {
            return stream::line(ctx.out, "log", &l);
        }
        writeln!(ctx.out, "{}", page.line(&l, p))?;
        ctx.out.flush()
    };
    let ended = stream::follow(&s, (&interrupt, &|| host.reader_gone()), |f| {
        while let Some(l) = theirs.as_ref().and_then(Theirs::next) {
            line(l)?;
        }
        f.and_then(|f| f.log).map_or(Ok(()), &mut line)
    });
    s.cancel();
    let problem = match ended {
        Ended::Lost(d) => Some(d),
        Ended::Done => None,
    };
    if mode.json {
        let _ = stream::end(ctx.out, problem.as_ref());
    }
    Ok(Done {
        view: View::Streamed,
        problem,
    })
}

/// How lines are drawn.
#[derive(Debug, Clone)]
pub(crate) struct Page {
    /// Several services: each line says whose it is.
    prefix: bool,
    width: usize,
    zone: jiff::tz::TimeZone,
}

impl Page {
    /// How lines of `names` are drawn, each saying whose it is when there are several.
    pub(crate) fn of(ctx: &Ctx<'_>, names: &[String]) -> Page {
        Page {
            prefix: names.len() > 1,
            width: names.iter().map(|n| n.chars().count()).max().unwrap_or(0),
            zone: zone(ctx),
        }
    }

    /// One line (Go `formatLogLine`): the time on this machine's clock, whose it is when several are shown, a mark for
    /// stderr or a step, and the text as the service printed it.
    pub(crate) fn line(&self, l: &LogFrame, p: Paint) -> String {
        let mut b = p.dim(&self.clock(&l.time)).into_owned();
        b.push(' ');
        if self.prefix {
            let pad = self.width.saturating_sub(l.instance.chars().count());
            b.push_str(&p.dim(&format!("{}{} │ ", l.instance, " ".repeat(pad))));
        }
        let (stream, mut part) = l.stream.split_once(':').unwrap_or((l.stream.as_str(), ""));
        match stream {
            "e" => {
                b.push_str(&p.warn("err"));
                b.push(' ');
            }
            "s" => {
                b.push_str(&p.dim(&format!("[{part}]")));
                b.push(' ');
                part = "";
            }
            _ => {}
        }
        if !part.is_empty() {
            // one process of a service that runs several
            b.push_str(&p.dim(&format!("{part}:")));
            b.push(' ');
        }
        b.push_str(&l.line);
        b
    }

    fn clock(&self, t: &Timestamp) -> String {
        crate::clock::wall(t, &self.zone)
    }
}

/// This machine's time zone (`TZ`, read through the run's host).
pub(crate) fn zone(ctx: &Ctx<'_>) -> jiff::tz::TimeZone {
    crate::clock::zone(ctx.var("TZ").as_deref())
}

/// The lines read, and how to draw them.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    lines: Vec<LogFrame>,
    /// Those that wait for an image.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting: Vec<Waiting>,
    /// Those whose run before this one crashed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    crashed: Vec<Crashed>,
    /// The one service asked about, for "has not printed anything yet".
    #[serde(skip)]
    alone: Option<String>,
    #[serde(skip)]
    page: Page,
}

impl Report {
    pub(crate) fn human(&self, p: Paint) -> String {
        let crashed = self.crashed.iter().map(|c| match &self.alone {
            Some(_) => c.line(),
            None => format!("{}: {}", c.instance, c.line()),
        });
        let waiting = self.waiting.iter().map(Waiting::line).chain(crashed);
        let waiting = waiting.map(|w| format!("{}\n", p.dim(&w)));
        if self.lines.is_empty()
            && self.waiting.is_empty()
            && self.crashed.is_empty()
            && let Some(name) = &self.alone
        {
            return format!(
                "{}\n",
                p.dim(&format!("{name} has not printed anything yet"))
            );
        }
        self.lines
            .iter()
            .map(|l| self.page.line(l, p) + "\n")
            .chain(waiting)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_control::PullingView;

    fn one(name: &str, state: &str, needs: &[&str]) -> InstanceView {
        InstanceView {
            name: name.into(),
            state: state.into(),
            needs: needs.iter().map(|n| (*n).to_owned()).collect(),
            ..InstanceView::default()
        }
    }

    #[test]
    fn a_service_that_waits_for_an_image_says_so_in_its_logs() {
        let said = "pulling postgres:18 · 2 of 6 layers, 643 MB in all";
        let mut db = one("db", "booting", &[]);
        db.pulling = Some(PullingView {
            said: said.into(),
            ..PullingView::default()
        });
        let views = [
            db,
            one("api", "booting", &["db"]),
            one("asleep", "reaped", &["db"]),
            one("mail", "active", &[]),
        ];
        let lines = |names: &[&str]| -> Vec<String> {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            let all = waiting_in(&views, &names);
            all.iter().map(Waiting::line).collect()
        };
        assert_eq!(lines(&["db"]), [format!("db waits for an image: {said}")]);
        assert_eq!(lines(&["api"]).len(), 1);
        assert!(lines(&["asleep"]).is_empty() && lines(&["mail"]).is_empty());
        // Together, the image is said once.
        assert_eq!(lines(&["api", "db", "mail"]).len(), 1);
    }
}
