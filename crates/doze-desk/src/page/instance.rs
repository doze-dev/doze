//! An instance's page (Go `view.InstanceOf`), as the Instance, Cache, Mailpit, Task, AppLogs and Crash boards lay it
//! out: the head line, the tabs, and the cards of the overview. Every word comes from `doze-display`; the app draws
//! this and derives no fact of its own.

use super::console::{self, Node};
use super::logs::{self, Line};
use super::parts::{self, Chart, Countdown, Crash, Kv, Pill, Proc, Recent, RunRow};
use super::side::{self, Side};
use super::time::Zone;
use crate::convert;
use crate::ring::LogRing;
use crate::view::StackView;
use doze_display::{self as words, Kind, Look, Tone};
use std::time::SystemTime;

/// One tab of the page: its id (`overview`, `logs`, `last run`, `web console`, `console:<id>`) and the title drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTab {
    pub id: String,
    pub title: String,
}

/// One thing it boots first, with its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedChip {
    pub name: String,
    pub known: bool,
    pub look: Option<Look>,
    pub glyph: &'static str,
    pub task: bool,
}

/// The overview's charts, from the instance's meters.
#[derive(Debug, Clone, PartialEq)]
pub struct Vitals {
    pub ram: Chart,
    pub cpu: Chart,
    pub conns: Chart,
}

/// A console block a module adds to the overview, after the card named (`connect`, `awake`, `vitals`, `recent`).
#[derive(Debug, Clone, PartialEq)]
pub struct Extend {
    pub after: String,
    pub node: Node,
}

/// One condition its processes report, as the overview's health card lists it, with the fixes Needs you offers (all but
/// "Open": this is the page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unwell {
    pub title: String,
    pub detail: String,
    /// `bad`: drawn as a problem; else a warning.
    pub bad: bool,
    pub fixes: Vec<crate::attention::Fix>,
}

/// An instance's page.
#[derive(Debug, Clone, PartialEq, Default)]
#[allow(clippy::struct_excessive_bools)] // WHY: the head switch's four states, as Go's page carries them
pub struct InstancePage {
    pub stack: String,
    pub name: String,
    pub kind: Kind,
    pub engine: String,
    pub version: String,
    pub look: Option<Look>,
    /// Waking for minutes with no word from it, as Needs you says it; empty otherwise.
    pub stuck: String,
    /// The switch: on, turned off, paused in doze.hcl, pinned awake.
    pub on: bool,
    pub off: bool,
    pub paused: bool,
    pub pinned: bool,
    /// The line beside the name: `postgres 17 · awake for 14m · pid 612`.
    pub path: String,
    pub because: String,
    pub hint: Option<String>,
    pub up: String,
    pub pid: i64,
    pub run: String,
    pub connect: Vec<Kv>,
    pub holders: Vec<Pill>,
    pub sleeps: String,
    pub dozing: Option<Countdown>,
    /// The web console's address, when it has one.
    pub web: String,
    pub tabs: Vec<PageTab>,
    pub needs: Vec<NeedChip>,
    /// What its running processes say is wrong, worst first; empty when nothing is, or it is not running.
    pub unwell: Vec<Unwell>,
    pub vitals: Option<Vitals>,
    pub recent: Vec<Recent>,
    pub runs: Vec<RunRow>,
    pub crash: Option<Crash>,
    pub extend: Vec<Extend>,
    pub procs: Vec<Proc>,
    pub side: Vec<Side>,
    /// The stack has no instance of that name.
    pub missing: bool,
}

impl InstancePage {
    /// Serving: awake or dozing, for the verbs that need it.
    pub fn serving(&self) -> bool {
        matches!(self.look, Some(Look::Awake | Look::Dozing))
    }

    /// A task.
    pub fn is_task(&self) -> bool {
        self.kind == Kind::Task
    }

    /// The address a browser opens (`o`), when it has one.
    pub fn url(&self) -> Option<&str> {
        self.connect
            .iter()
            .map(|r| r.copy.as_str())
            .find(|c| c.starts_with("http://") || c.starts_with("https://"))
    }

    /// What `y` copies: the URL or the address.
    pub fn copy_line(&self) -> Option<&str> {
        self.connect
            .iter()
            .find(|r| r.k == super::parts::URL || r.k == super::parts::ADDRESS)
            .map(|r| r.copy.as_str())
            .filter(|c| !c.is_empty())
    }
}

/// The page of `name` in `st` at `now`. `ring` is the stack's log ring, for a crash's last lines and each run's
/// number in the logs.
pub fn instance_page(
    st: &StackView,
    name: &str,
    ring: Option<&LogRing>,
    now: SystemTime,
    zone: Zone,
) -> InstancePage {
    let snap = st.words_at(now);
    let mut out = InstancePage {
        stack: st.name.clone(),
        name: name.to_owned(),
        side: side::side(&snap),
        ..InstancePage::default()
    };
    let (Some(wire), Some(v)) = (st.instance(name), snap.find(name)) else {
        out.missing = true;
        return out;
    };
    let look = words::look(v);
    out.kind = v.kind;
    out.engine.clone_from(&wire.engine);
    out.version.clone_from(&wire.version);
    out.pid = wire.pid;
    out.run.clone_from(&wire.run);
    out.look = Some(look);
    out.on = words::switch_on(v);
    out.off = v.disabled && !v.paused;
    (out.paused, out.pinned) = (v.paused, v.keep_awake);
    out.because = words::brief(v, &snap, now);
    out.hint = words::hint(v, &snap, now);
    if v.state.awake()
        && !v.last_word
        && let Some(d) = v.started_at.and_then(|s| now.duration_since(s).ok())
    {
        out.up = words::ago(d);
    }
    out.path = parts::path_line(wire, v, look, &out.up, &out.because, now);
    if words::has_web(v) {
        out.web = words::web_url(v).to_owned();
    }
    // Console tabs and extension blocks are a module's alone: any other kind is the standard page.
    let console = st.consoles.get(name).filter(|_| v.kind == Kind::Module);
    out.tabs = tabs(v, console.and_then(|c| c.words.as_deref()));
    out.connect = parts::with_direct(wire, parts::connect_rows(wire, v));
    out.extend = console
        .map(|c| {
            console::extensions(c)
                .into_iter()
                .map(|(after, node)| Extend { after, node })
                .collect()
        })
        .unwrap_or_default();
    (out.holders, out.sleeps) = parts::holders(v, st.idle_timeout);
    out.dozing = parts::countdown(v, st.idle_timeout, now);
    out.needs = needs(v, &snap);
    out.vitals = vitals(st, name, v);
    out.unwell = unwell(v);
    out.recent = parts::recent(st.events.said(), name, &st.dir, zone);
    out.stuck = crate::attention::stuck_waking(st, v, now)
        .filter(|_| !v.last_word)
        .map(|it| it.detail)
        .unwrap_or_default();
    if v.kind == Kind::Task {
        out.runs = parts::runs(st.events.said(), v, now, zone);
        if let Some(ring) = ring {
            parts::match_runs(&mut out.runs, &logs::runs_of(ring, name));
        }
    }
    if words::troubled(v) && v.kind != Kind::Task {
        let last = ring
            .map(|r| last_run(r, name, now, zone))
            .unwrap_or_default();
        out.crash = Some(parts::crash(v, now, last));
    }
    out.procs = parts::procs(wire);
    out
}

/// Its conditions while it runs, each with its fixes (the page itself left out).
fn unwell(v: &words::Instance) -> Vec<Unwell> {
    if words::unwell(v).is_none() {
        return Vec::new();
    }
    v.checks
        .iter()
        .map(|c| Unwell {
            title: words::without_command(&c.title, &v.name),
            detail: c.detail.clone(),
            bad: c.level == words::Unwell::Bad,
            fixes: crate::attention::health_fixes(c)
                .into_iter()
                .filter(|f| f.kind != crate::attention::FixKind::Show)
                .collect(),
        })
        .collect()
}

/// The tabs, every service opening on its overview, as the inside boards do; titles as the page writes them.
fn tabs(v: &words::Instance, spec: Option<&words::ConsoleSpec>) -> Vec<PageTab> {
    let mut tabs: Vec<PageTab> = words::tabs(v, spec)
        .into_iter()
        .map(|t| PageTab {
            id: t.id.into_owned(),
            title: t.title.into_owned(),
        })
        .collect();
    if v.kind != Kind::Task {
        match tabs.iter().position(|t| t.id == words::TAB_OVERVIEW) {
            None => tabs.insert(
                0,
                PageTab {
                    id: words::TAB_OVERVIEW.to_owned(),
                    title: "overview".to_owned(),
                },
            ),
            Some(at) if at > 0 => {
                let t = tabs.remove(at);
                tabs.insert(0, t);
            }
            Some(_) => {}
        }
        // A module with a console and a Web UI of its own keeps both: Go's tabs dropped the Web UI as soon
        // as the console arrived, though the module said to open on it.
        if words::has_web(v) && !tabs.iter().any(|t| t.id == words::TAB_WEB) {
            tabs.insert(
                1.min(tabs.len()),
                PageTab {
                    id: words::TAB_WEB.to_owned(),
                    title: words::TAB_WEB.to_owned(),
                },
            );
        }
    }
    name_console_tabs(&mut tabs, &v.engine);
    tabs
}

/// A module's tabs titled as the app's own are: a capital first, as `Overview` and `Logs` are. No two tabs share a
/// title: one the app already uses (a module's "overview" beside the app's Overview) takes the module's name before
/// it ("Gauge overview"); a module's own repeat is numbered ("Requests 2").
pub fn name_console_tabs(tabs: &mut [PageTab], engine: &str) {
    let apps: Vec<String> = tabs
        .iter()
        .filter(|t| !t.id.starts_with("console:"))
        .map(|t| match t.id.as_str() {
            words::TAB_WEB => "web ui".to_owned(),
            words::TAB_LAST_RUN => "last run".to_owned(),
            id => id.to_lowercase(),
        })
        .collect();
    let mut taken = apps.clone();
    for t in tabs.iter_mut().filter(|t| t.id.starts_with("console:")) {
        let mut title = capital(t.title.trim());
        if title.is_empty() {
            title = "Console".to_owned();
        }
        if apps.contains(&title.to_lowercase()) && !engine.is_empty() {
            title = format!("{} {}", capital(engine), t.title.trim().to_lowercase());
        }
        let base = title.clone();
        let mut n = 2;
        while taken.contains(&title.to_lowercase()) {
            title = format!("{base} {n}");
            n += 1;
        }
        taken.push(title.to_lowercase());
        t.title = title;
    }
}

/// The words with a capital first letter, the rest as they are ("activity" is "Activity", "OLTP load" stays).
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The title a tab is drawn with (the page's `tabTitle`): `Overview`, `Logs`, `Runs · 3`, `Console`, the module's.
pub fn tab_title(t: &PageTab, page: &InstancePage) -> String {
    let runs = page.runs.len();
    match t.id.as_str() {
        words::TAB_OVERVIEW => "Overview".to_owned(),
        words::TAB_LAST_RUN if runs > 0 => "Last run".to_owned(),
        words::TAB_LAST_RUN => "Overview".to_owned(),
        words::TAB_LOGS if page.is_task() && runs > 0 => format!("Runs · {runs}"),
        words::TAB_LOGS if page.is_task() && page.look == Some(Look::Running) => {
            "Runs · running now".to_owned()
        }
        words::TAB_LOGS if page.is_task() => "Runs · none yet".to_owned(),
        words::TAB_LOGS => "Logs".to_owned(),
        // Beside a module's own console tabs, its web console is its Web UI: two tabs called console say nothing.
        words::TAB_WEB if page.tabs.iter().any(|x| x.id.starts_with("console:")) => {
            "Web UI".to_owned()
        }
        words::TAB_WEB => "Console".to_owned(),
        _ => t.title.clone(),
    }
}

fn needs(v: &words::Instance, snap: &words::Snapshot) -> Vec<NeedChip> {
    words::needs(v, snap)
        .into_iter()
        .map(|n| NeedChip {
            name: n.name.to_owned(),
            known: n.known.is_some(),
            look: n.known.map(|k| k.look),
            glyph: n.glyph().unwrap_or("?"),
            task: snap.find(n.name).is_some_and(|o| o.kind == Kind::Task),
        })
        .collect()
}

/// Figures only while it serves: a crashing or waking process's last numbers would read as live.
fn vitals(st: &StackView, name: &str, v: &words::Instance) -> Option<Vitals> {
    let s = st.series.get(name).filter(|s| !s.is_empty())?;
    if !words::awake_now(v) {
        return None;
    }
    let mut cpu = parts::chart(&s.cpu, words::pct, "of one core");
    if let Some(&last) = s.cpu.last() {
        cpu.now = words::cores(last);
        // The figure says "cores" already ("<0.01 cores"); Go's "cores · 0% of one" said it twice.
        cpu.sub = format!("{} of one core", words::pct(last));
    }
    let mut conns = parts::chart(&s.conns, words::count, "connections");
    if conns.now == "1" {
        "connection".clone_into(&mut conns.sub);
    }
    Some(Vitals {
        ram: parts::chart(&s.ram, words::bytes_label, "resident"),
        cpu,
        conns,
    })
}

/// How many of its last run's lines a crash shows.
const LAST_LINES: usize = 8;

/// Its last run's tail: what it said before it exited, from that run only, at most [`LAST_LINES`]. The ring is walked
/// from its end, and only the lines shown are read for their level: this runs on every batch while the page is open.
fn last_run(ring: &LogRing, name: &str, now: SystemTime, zone: Zone) -> Vec<Line> {
    let run = ring.of(name).map(|l| l.run).max().unwrap_or(0);
    let mut lines: Vec<Line> = ring
        .of(name)
        .rev()
        .filter(|l| l.run == run)
        .take(LAST_LINES)
        .map(|l| logs::line_of(&l, false, now, zone))
        .collect();
    lines.reverse();
    lines
}

/// The tone a need's glyph is drawn in.
pub fn need_tone(n: &NeedChip) -> Tone {
    n.look.map_or(Tone::Dim, Look::tone)
}

/// The instance as the words read it, for the app's own small questions (is it a module, an app).
pub fn words_of(st: &StackView, name: &str) -> Option<words::Instance> {
    st.instance(name).map(convert::instance)
}

#[cfg(test)]
mod tests {
    use super::{PageTab, last_run, name_console_tabs};
    use crate::page::logs::{self, Line};
    use crate::page::time::Zone;
    use crate::ring::{LINES_KEPT, LogRing};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn push(ring: &mut LogRing, instance: &str, run: i64, at: u64, line: &str) {
        ring.push(&doze_control::LogFrame {
            instance: instance.to_owned(),
            run,
            time: doze_control::Timestamp::from_system_time(UNIX_EPOCH + Duration::from_secs(at)),
            line: line.to_owned(),
            ..Default::default()
        });
    }

    /// The tail as it was read before: every line of the last run formatted, the first ones let go.
    fn whole(ring: &LogRing, name: &str, now: SystemTime) -> Vec<Line> {
        let run = logs::runs_of(ring, name).last().copied().unwrap_or(0);
        let mut lines: Vec<Line> = ring
            .of(name)
            .filter(|l| run == 0 || l.run == run)
            .map(|l| logs::line_of(&l, false, now, Zone::UTC))
            .collect();
        lines.drain(..lines.len().saturating_sub(8));
        lines
    }

    #[test]
    fn a_crash_shows_its_last_runs_last_eight_lines() {
        let now = UNIX_EPOCH;
        let mut ring = LogRing::new();
        assert_eq!(last_run(&ring, "api", now, Zone::UTC), []);
        // Two services and several runs, mixed; runs 0 (none said) and lines of an older run that come late.
        let runs = [0, 0, 1, 1, 2, 1, 3, 2, 3, 3, 1, 3, 0, 3, 2];
        for (i, run) in (0_u64..).zip(runs.into_iter().cycle().take(90)) {
            let who = if i % 3 == 0 { "web" } else { "api" };
            push(&mut ring, who, run, i, &format!("error: line {i}"));
            for name in ["api", "web", "nobody"] {
                assert_eq!(
                    last_run(&ring, name, now, Zone::UTC),
                    whole(&ring, name, now)
                );
            }
        }
        assert_eq!(last_run(&ring, "api", now, Zone::UTC).len(), 8);
        // A new run with little to say yet shows that little; a full ring has let the first lines go.
        push(&mut ring, "api", 9, 500, "one");
        assert_eq!(last_run(&ring, "api", now, Zone::UTC).len(), 1);
        for i in 0..LINES_KEPT as u64 {
            push(&mut ring, "web", 9, 1_000 + i, "x");
        }
        assert_eq!(last_run(&ring, "api", now, Zone::UTC), []);
        assert_eq!(
            last_run(&ring, "web", now, Zone::UTC),
            whole(&ring, "web", now)
        );
    }

    fn tabs(ids: &[(&str, &str)]) -> Vec<PageTab> {
        ids.iter()
            .map(|(id, title)| PageTab {
                id: (*id).to_owned(),
                title: (*title).to_owned(),
            })
            .collect()
    }

    fn titles(t: &[PageTab]) -> Vec<&str> {
        t.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn a_modules_tabs_read_like_the_apps_and_never_repeat_one() {
        let mut t = tabs(&[
            ("overview", "overview"),
            ("console:overview", "overview"),
            ("console:requests", "requests"),
            ("console:logs", "logs"),
            ("console:more", "requests"),
            ("logs", "logs"),
        ]);
        name_console_tabs(&mut t, "gauge");
        assert_eq!(
            titles(&t)[1..5],
            ["Gauge overview", "Requests", "Gauge logs", "Requests 2"]
        );
        // The whole console, untitled or called "console", is Console; the Web UI is a tab of its own.
        let mut t = tabs(&[
            ("overview", "overview"),
            ("web console", "web console"),
            ("console:_", "console"),
            ("logs", "logs"),
        ]);
        name_console_tabs(&mut t, "kafka");
        assert_eq!(titles(&t)[2], "Console");
        let mut t = tabs(&[("console:x", " ")]);
        name_console_tabs(&mut t, "");
        assert_eq!(titles(&t), ["Console"]);
    }
}
