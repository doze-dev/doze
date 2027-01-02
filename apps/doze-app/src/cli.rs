//! The command line.
//!
//! ```text
//! doze-app [FOLDER | doze://…] [--show NAME] [--menu-bar]      the app (a second launch hands these to the first)
//! doze-app open [FOLDER | doze://…] [--show NAME]               hand over to the running app, or start it on its own
//!          [--fixture NAME | --synth N]                         a fixture stack instead of the doze home (dev builds)
//! doze-app shot --fixture market --screen map --mode light --size 1280x800 --out x.png
//!          [--select NAME] [--hover NAME] [--zoom Z] [--at X,Y] [--find TEXT] [--synth N] [--reduce-motion] [--wait MS]
//!          --screen instance --select api [--tab logs|console:ID|last run] [--hold PORT]
//!          --screen logs [--filter TEXT] [--find-mode] [--level 0-3] [--at 0,N] [--lines N]   a log: line N at the top
//!          --screen instance --tab console:ID [--filter TEXT] [--sort N[:down]]   a console's focused table
//!          --screen containers [--tab images|volumes|engine] [--select NAME [--tab logs|shell|inspect]]
//!          --screen map [--map lines,tile,trouble,hood:N,fly:P,region:NAME]
//!          --act sleep|restart|reset|reset-typed|stop|remove|action|action-typed|copy|toast-fail|recent|preflight|start
//!                |busy|failed|restart-refused|library-busy|verb-busy|empty|empty-found|clean|clean-busy   (done before the shot)
//! doze-app bench [--fixture NAME | --synth N] [--idle SECONDS]  first-frame time, then idle for a memory reading
//! doze-app bench --fixture shop --logs [--follow S] [--display N]  the logs viewer: 100k lines scrolled, then followed
//! doze-app bench --fixture medium-150 --map                         the Map: frames while it pans, zooms and hovers
//! doze-app bench [--idle S] [--closed S]                         with no fixture: $DOZE_HOME (a fixture served apart)
//!          [--display N] [--in-use | --hidden] [--at 12,30,60] [--check [--budget MB] [--per-minute N]]
//!          [--screen home|tiles|list|map|grid|service|logs|containers] [--select NAME] [--tab ID] [--on-top]
//!          [--settled MB] [--hidden-after MB] [--closed-budget MB] [--drawables N]      limits of --check (bench/limits.rs)
//!          [--real [N]]                             a real stack of N services under its own daemon (bench/real.rs)
//!          [--churn]                                maximise, resize, minimise, hide and bring back (bench/churn.rs)
//! doze-app said --home PATH [--doze PATH]                        what the screens say of a real home's shared containers, as JSON
//! doze-app fixture-serve NAME ROOT                               a fixture daemon alone, on its own socket under ROOT/home
//! doze-app status | logs | wake | …                              the doze CLI, whole (main.rs `as_cli`)
//! ```

use std::path::PathBuf;

use crate::theme::Mode;

/// Where the stacks come from.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct From {
    pub(crate) fixture: Option<String>,
    pub(crate) synth: Option<usize>,
    /// The containers engine's state, by the name of a desk fixture (`--engine day`), over a fixture or a live home.
    pub(crate) engine: Option<String>,
}

/// `doze-app [...]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct App {
    /// What a second launch would forward: everything but the source flags.
    pub(crate) forward: Vec<String>,
    pub(crate) from: From,
    /// Start in the menu bar only.
    pub(crate) menu_bar: bool,
}

/// Which screen a shot renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Screen {
    #[default]
    Map,
    Palette,
    Help,
    /// The Library, the first tab.
    Library,
    /// A stack's page in its Tiles, List or Grid view, or its Setup tab.
    Tiles,
    List,
    Grid,
    Setup,
    /// An instance's page: `--select NAME`, `--tab ID`.
    Instance,
    /// All logs.
    Logs,
    /// Settings, at a part.
    General,
    Machine,
    About,
    /// The Containers tab: `--tab images|volumes|engine`, or a container's page `--select NAME [--tab logs|shell|inspect]`.
    Containers,
}

/// `doze-app shot ...`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Shot {
    pub(crate) from: From,
    pub(crate) screen: Screen,
    pub(crate) mode: Mode,
    pub(crate) size: (f32, f32),
    pub(crate) out: PathBuf,
    pub(crate) select: Option<String>,
    pub(crate) hover: Option<String>,
    pub(crate) zoom: Option<f32>,
    pub(crate) at: Option<(f64, f64)>,
    pub(crate) find: Option<String>,
    pub(crate) reduce: bool,
    /// The stack shown, by name (else the fixture's running one).
    pub(crate) stack: Option<String>,
    /// The rows' density: compact, cosy, roomy.
    pub(crate) density: Option<String>,
    /// The instance page's tab.
    pub(crate) tab: Option<String>,
    /// A port the shot holds while it renders (a port clash needs a real holder).
    pub(crate) hold: Option<u16>,
    /// The logs' filter, level and find mode.
    pub(crate) filter: Option<String>,
    pub(crate) level: Option<u8>,
    /// A console tab: its focused table ordered by column N (`N`, or `N:down`).
    pub(crate) sort: Option<String>,
    pub(crate) find_mode: bool,
    /// Something done before the shot: a dialog asked for, a stack action started, a folder opened.
    pub(crate) act: Option<String>,
    /// ⌘K's box, its scope (`stack` or `stack/service`), and ⏎ on the row highlighted.
    pub(crate) query: Option<String>,
    pub(crate) scope: Option<String>,
    pub(crate) enter: bool,
    /// Needs you's surface over the page: `bell`, `alerts`, `away`; or `note`, a notification said in the app;
    /// on the Containers tab `status=asleep` (or `stopped`, `all`) presses that filter, and `fold=`, `group-menu=`, `stop=`, `stop-all=`
    /// and `start-all=` act on a group or a row (`shotover::group`), and `setting=LABEL` opens the Engine page's sheet
    /// for one setting (`shotover::setting`).
    pub(crate) over: Option<String>,
    /// Needs you sees this machine not set up (names and a domain), as Go's fixture server did.
    pub(crate) machine_unset: bool,
    /// How long to wait before the shot, in ms (`--wait`): for what only time shows, a daemon gone quiet.
    pub(crate) wait: u64,
    /// Lines the fixture daemon prints for the instance `--select` names before the shot (`--lines N`): a long log.
    pub(crate) lines: usize,
    /// The Map's state for the shot, comma-separated: `lines`, `tile`, `trouble`, `hood:N` (on the selection),
    /// `fly:P` (find's flight to the selection, held at share P of the way), `region:NAME` (opened).
    pub(crate) map: Option<String>,
    /// A real doze home to shoot (its stacks' daemons), in place of a fixture (`--home PATH`).
    pub(crate) home: Option<PathBuf>,
}

/// `doze-app bench ...`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Bench {
    pub(crate) from: From,
    pub(crate) idle: u64,
    /// How long it stays up after the window closes (`--closed`, default 10 s), for a reading of the closed app.
    pub(crate) closed: Option<u64>,
    /// The logs viewer under load instead (`--logs`), following for `follow` seconds.
    pub(crate) logs: bool,
    pub(crate) follow: u64,
    /// The Map under load instead (`--map`): frames drawn offscreen while it pans, zooms and hovers.
    pub(crate) map: bool,
    /// The display the window opens on, by index (`--display N`); the main one when none.
    pub(crate) display: Option<usize>,
    /// The window counts as in use when it opens (`--in-use`): its clocks run for a while, then it is left alone.
    pub(crate) in_use: bool,
    /// Fail when the window left alone draws, or passes `budget` MB (`--check`, `--budget MB`).
    pub(crate) check: bool,
    pub(crate) budget: Option<f64>,
    /// `--check`: how many frames a minute a window glanced at (on screen, untouched) may draw, its words written to
    /// the minute (`--per-minute N`, default 2).
    pub(crate) per_minute: u64,
    /// The window is hidden once open (`--hidden`: the app hides, as ⌘H would), so its idle reading is a covered
    /// window's; `--check` then allows no frame at all.
    pub(crate) hidden: bool,
    /// Footprint readings this many seconds after the window opens (`--at 12,30,60`), as `footprint_at_s S MB`.
    pub(crate) at: Vec<u64>,
    /// The page the idle window is left on (`--screen home|tiles|list|map|grid|service|logs|containers`), and the
    /// service a service's page shows (`--select NAME`).
    pub(crate) screen: crate::bench::stage::Screen,
    pub(crate) select: Option<String>,
    /// The tab that service's page opens on (`--tab console:_`): an idle console tab is measured too.
    pub(crate) tab: Option<String>,
    /// A real stack of this many services under its own daemon, on a throwaway home (`--real [N]`, 13 by default).
    pub(crate) real: Option<usize>,
    /// `--check`: the footprint the window must fall back under by the end of the idle time (`--settled MB`), the
    /// redraw floor gone, and the closed window's (`--closed-budget MB`), read at the end of `--closed`.
    pub(crate) settled: Option<f64>,
    pub(crate) closed_budget: Option<f64>,
    /// `--check`: the window is hidden once it has been still, and may then hold this much (`--hidden-after MB`).
    pub(crate) hidden_after: Option<f64>,
    /// `--check`: the drawables a window may hold while still, and hidden after use (`--drawables N`); closed, none.
    pub(crate) drawables: Option<usize>,
    /// The window floats over the others, on every Space (`--on-top`), so a reading on a busy screen is an on-screen
    /// window's, not a covered one's.
    pub(crate) on_top: bool,
    /// After the idle reading, the window is put through what a person does to it (`--churn`): maximised and
    /// restored, resized, minimised and brought back, hidden and shown (bench/churn.rs).
    pub(crate) churn: bool,
}

/// What to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cmd {
    App(App),
    /// `doze-app open ...`: hand over to a running app, or start one on its own (`crate::open`).
    Open(App),
    Shot(Box<Shot>),
    Bench(Bench),
    /// `doze-app fixture-serve NAME ROOT`: a fixture daemon alone, on its stack's own socket under `ROOT/home`, so an app
    /// in another process can be measured without the fixture in it (feature `fixtures`).
    FixtureServe(String, std::path::PathBuf),
    /// `doze-app said --home PATH [--doze PATH]`: what the screens say of the shared containers of a real home, as lines
    /// of JSON, and the doze that starts its stacks (`crate::said`, feature `capture`).
    Said(PathBuf, Option<PathBuf>),
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn number<T: std::str::FromStr>(s: &str, flag: &str) -> Result<T, String> {
    s.parse()
        .map_err(|_| format!("{flag}: `{s}` is not a number"))
}

/// Reads the arguments (without the program name).
pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Cmd, String> {
    let mut args = args.into_iter().peekable();
    match args.peek().map(String::as_str) {
        Some("shot") => {
            args.next();
            shot(args).map(|s| Cmd::Shot(Box::new(s)))
        }
        Some("bench") => {
            args.next();
            bench(args).map(Cmd::Bench)
        }
        Some("open") => {
            args.next();
            app(args).map(Cmd::Open)
        }
        Some("fixture-serve") => {
            args.next();
            let name = value(&mut args, "fixture-serve")?;
            let root = value(&mut args, "fixture-serve")?;
            Ok(Cmd::FixtureServe(name, root.into()))
        }
        Some("said") => {
            args.next();
            match args.next().as_deref() {
                Some("--home") => {
                    let home = value(&mut args, "--home")?.into();
                    let doze = match args.next().as_deref() {
                        Some("--doze") => Some(value(&mut args, "--doze")?.into()),
                        _ => None,
                    };
                    Ok(Cmd::Said(home, doze))
                }
                _ => Err("said needs --home PATH: never the real home by default".into()),
            }
        }
        _ => app(args).map(Cmd::App),
    }
}

/// A source flag, if `a` is one.
fn source(
    a: &str,
    args: &mut impl Iterator<Item = String>,
    from: &mut From,
) -> Result<bool, String> {
    match a {
        "--fixture" => from.fixture = Some(value(args, a)?),
        "--synth" => from.synth = Some(number(&value(args, a)?, a)?),
        "--engine" => from.engine = Some(value(args, a)?),
        _ => return Ok(false),
    }
    Ok(true)
}

fn app(mut args: impl Iterator<Item = String>) -> Result<App, String> {
    let mut out = App::default();
    while let Some(a) = args.next() {
        if source(&a, &mut args, &mut out.from)? {
            continue;
        }
        match a.as_str() {
            "--menu-bar" => out.menu_bar = true,
            "--show" => {
                out.forward.push(a);
                out.forward.push(value(&mut args, "--show")?);
            }
            s if s.starts_with('-') && !s.starts_with("--show=") => {
                return Err(format!("unknown flag {s}"));
            }
            _ => out.forward.push(a),
        }
    }
    Ok(out)
}

fn size(s: &str) -> Result<(f32, f32), String> {
    let (w, h) = s.split_once('x').ok_or("--size is WIDTHxHEIGHT")?;
    Ok((number(w, "--size")?, number(h, "--size")?))
}

/// A shot's flag that takes no value, if `a` is one.
fn switch(a: &str, s: &mut Shot) -> bool {
    match a {
        "--reduce-motion" => s.reduce = true,
        "--find-mode" => s.find_mode = true,
        "--machine-unset" => s.machine_unset = true,
        "--enter" => s.enter = true,
        _ => return false,
    }
    true
}

/// `--at X,Y`.
fn at(v: &str) -> Result<(f64, f64), String> {
    let (x, y) = v.split_once(',').ok_or("--at is X,Y")?;
    Ok((number(x, "--at")?, number(y, "--at")?))
}

fn shot(mut args: impl Iterator<Item = String>) -> Result<Shot, String> {
    let mut s = Shot {
        size: (1280., 800.),
        out: PathBuf::from("shot.png"),
        mode: Mode::Dark,
        ..Shot::default()
    };
    while let Some(a) = args.next() {
        if source(&a, &mut args, &mut s.from)? {
            continue;
        }
        if switch(&a, &mut s) {
            continue;
        }
        let v = value(&mut args, &a)?;
        match a.as_str() {
            "--screen" => {
                s.screen = match v.as_str() {
                    "map" => Screen::Map,
                    "palette" => Screen::Palette,
                    "help" => Screen::Help,
                    "library" => Screen::Library,
                    "tiles" => Screen::Tiles,
                    "list" => Screen::List,
                    "grid" => Screen::Grid,
                    "setup" => Screen::Setup,
                    "instance" => Screen::Instance,
                    "logs" => Screen::Logs,
                    "general" | "settings" => Screen::General,
                    "machine" => Screen::Machine,
                    "about" => Screen::About,
                    "containers" => Screen::Containers,
                    _ => {
                        return Err(format!(
                            "--screen: no screen {v} (library, tiles, list, map, grid, setup, palette, help, instance, logs, general, machine, about, containers)"
                        ));
                    }
                }
            }
            "--mode" => {
                s.mode =
                    Mode::parse(&v).ok_or(format!("--mode: {v} is not dark, light or system"))?
            }
            "--size" => s.size = size(&v)?,
            "--out" => s.out = PathBuf::from(v),
            "--select" => s.select = Some(v),
            "--hover" => s.hover = Some(v),
            "--zoom" => s.zoom = Some(number(&v, "--zoom")?),
            "--find" => s.find = Some(v),
            "--stack" => s.stack = Some(v),
            "--density" => s.density = Some(v),
            "--tab" => s.tab = Some(v),
            "--hold" => s.hold = Some(number(&v, "--hold")?),
            "--filter" => s.filter = Some(v),
            "--sort" => s.sort = Some(v),
            "--level" => s.level = Some(number(&v, "--level")?),
            "--act" => s.act = Some(v),
            "--query" => s.query = Some(v),
            "--scope" => s.scope = Some(v),
            "--over" => s.over = Some(v),
            "--wait" => s.wait = number(&v, "--wait")?,
            "--lines" => s.lines = number(&v, "--lines")?,
            "--map" => s.map = Some(v),
            "--home" => s.home = Some(PathBuf::from(v)),
            "--at" => s.at = Some(at(&v)?),
            _ => return Err(format!("shot: unknown flag {a}")),
        }
    }
    Ok(s)
}

fn bench(args: impl Iterator<Item = String>) -> Result<Bench, String> {
    let mut args = args.peekable();
    let mut b = Bench {
        idle: 20,
        follow: 30,
        per_minute: 2,
        ..Bench::default()
    };
    while let Some(a) = args.next() {
        if source(&a, &mut args, &mut b.from)? {
            continue;
        }
        match a.as_str() {
            "--idle" => b.idle = number(&value(&mut args, &a)?, "--idle")?,
            "--closed" => b.closed = Some(number(&value(&mut args, &a)?, "--closed")?),
            "--logs" => b.logs = true,
            "--map" => b.map = true,
            "--in-use" => b.in_use = true,
            "--check" => b.check = true,
            "--hidden" => b.hidden = true,
            "--per-minute" => b.per_minute = number(&value(&mut args, &a)?, "--per-minute")?,
            "--at" => {
                b.at = value(&mut args, &a)?
                    .split(',')
                    .map(|s| number(s.trim(), "--at"))
                    .collect::<Result<_, _>>()?;
            }
            "--budget" => b.budget = Some(number(&value(&mut args, &a)?, "--budget")?),
            "--display" => b.display = Some(number(&value(&mut args, &a)?, "--display")?),
            "--follow" => b.follow = number(&value(&mut args, &a)?, "--follow")?,
            "--screen" => {
                let v = value(&mut args, &a)?;
                b.screen = crate::bench::stage::Screen::parse(&v)
                    .ok_or_else(|| format!("bench: no screen {v}"))?;
            }
            "--select" => b.select = Some(value(&mut args, &a)?),
            "--tab" => b.tab = Some(value(&mut args, &a)?),
            "--on-top" => b.on_top = true,
            "--churn" => b.churn = true,
            "--real" => {
                b.real = Some(match args.peek().and_then(|n| n.parse().ok()) {
                    Some(n) => {
                        args.next();
                        n
                    }
                    None => 13,
                });
            }
            "--settled" => b.settled = Some(number(&value(&mut args, &a)?, "--settled")?),
            "--closed-budget" => {
                b.closed_budget = Some(number(&value(&mut args, &a)?, "--closed-budget")?);
            }
            "--hidden-after" => {
                b.hidden_after = Some(number(&value(&mut args, &a)?, "--hidden-after")?);
            }
            "--drawables" => b.drawables = Some(number(&value(&mut args, &a)?, "--drawables")?),
            _ => return Err(format!("bench: unknown flag {a}")),
        }
    }
    Ok(b)
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
