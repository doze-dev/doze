//! doze's desktop app: a native GPUI window over the doze daemon, and the menu-bar item.
//!
//! This is M0: the shell (activation, the one window and its frame, single instance with argument forwarding, the
//! menu-bar item, `doze://` links, folders dropped on the window), the look (Graphite, dark and light, from
//! doze's own tokens), the action table (keymap, menus, ⌘K, the help sheet and every key chip from one table), the
//! Map, and `shot` and `bench`. Every screen reads the doze-desk hub (`source`).
//!
//! Lint carve-outs, written down: none in this crate. It keeps the workspace's lints,
//! including no `unsafe` (the menu-bar item and the Dock badge are `doze_os::ui`), no `unwrap`, no indexing, functions
//! under 70 lines and files under 450. Two workspace-level differences: it is not a default member (GPUI is a few
//! hundred crates and needs Metal), and the vendored gpui-pre-apple patch is the root manifest's `[patch]`.

#![cfg_attr(
    test,
    allow(clippy::disallowed_methods, reason = "a test draws for nobody")
)]

mod act;
mod actions;
mod app;
mod around;
mod aside;
mod assets;
mod bench;
mod cli;
mod console;
mod containers;
#[cfg(feature = "fixtures")]
mod driver;
mod empty;
mod facts;
mod favourites;
#[cfg(feature = "fixtures")]
mod fixture;
mod handsoff;
mod held;
mod instance;
mod keeper;
mod keycap;
mod kit;
mod library;
mod link;
#[cfg(feature = "fixtures")]
mod logbench;
mod logs;
mod map;
mod model;
mod motion;
mod open;
mod outward;
mod overlays;
mod overview;
mod own;
mod power_off;
mod prefs;
#[cfg(feature = "capture")]
mod said;
mod settings;
mod shared_mark;
mod shell;
#[cfg(feature = "capture")]
mod shot;
#[cfg(feature = "capture")]
mod shot_act;
#[cfg(feature = "capture")]
mod shot_blocks;
#[cfg(feature = "capture")]
mod shot_m3;
#[cfg(feature = "capture")]
mod shot_shared;
#[cfg(feature = "capture")]
mod shotover;
mod single;
mod slider;
mod source;
mod stderr_log;
mod theme;
mod tray;
mod widgets;

/// doze's release version (`DOZE_VERSION`), or the crate's: for comparing versions, never for showing (a preview
/// build's crate version is 0.0.0, which is no version at all).
pub(crate) const VERSION: &str = match option_env!("DOZE_VERSION") {
    Some(v) => v,
    None => concat!("v", env!("CARGO_PKG_VERSION")),
};

/// doze's version as every surface shows it: the release (`0.3.0`), or `preview · <commit>` for a build that is not
/// one (doze-cli's [`doze_cli::ctx::shown_version`], so the app and `doze version` say the same).
pub(crate) fn version() -> &'static str {
    static SHOWN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SHOWN.get_or_init(doze_cli::ctx::shown_version)
}

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use source::Source;

/// The source a run reads: a fixture when one is named, else the doze home.
/// `--engine NAME` over a live home: a desk fixture's engine (shots only).
#[cfg(feature = "fixtures")]
fn live_engine(name: Option<&str>) -> anyhow::Result<Option<doze_desk::containers::EngineState>> {
    name.map(|n| {
        doze_desk::containers::fixtures::named(n)
            .ok_or_else(|| anyhow::anyhow!("--engine: no fixture named {n}"))
    })
    .transpose()
}

#[cfg(not(feature = "fixtures"))]
fn live_engine(name: Option<&str>) -> anyhow::Result<Option<doze_desk::containers::EngineState>> {
    match name {
        Some(_) => anyhow::bail!("--engine needs a build with the `fixtures` feature"),
        None => Ok(None),
    }
}

fn source_for(from: &cli::From, home: PathBuf) -> anyhow::Result<Source> {
    match (&from.fixture, from.synth) {
        (None, None) => Ok(Source::live(home, live_engine(from.engine.as_deref())?)),
        #[cfg(feature = "fixtures")]
        (name, synth) => Source::fixture(
            name.as_deref().unwrap_or("synthetic"),
            synth,
            from.engine.as_deref(),
        ),
        #[cfg(not(feature = "fixtures"))]
        _ => anyhow::bail!("--fixture and --synth need a build with the `fixtures` feature"),
    }
}

fn main() -> ExitCode {
    let launched = Instant::now();
    // `doze-app __daemon --config <path>`: a stack's daemon. The CLI the app carries starts its stacks' daemons as
    // this program (doze-cli's `daemon_exe` is the running program), as the `doze` binary's main does; without this the
    // app's Up started a daemon that exited at once ("unknown flag --config").
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == doze_daemon::ctl::ARG)
    {
        let args: Vec<String> = std::env::args_os()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return doze_daemon::entry::main(&args, &doze_cli::ctx::build());
    }
    if let Some(code) = own::as_cli() {
        return ExitCode::from(code);
    }
    stderr_log::init();
    match cli::parse(std::env::args().skip(1)) {
        Ok(cli::Cmd::App(a)) => app::run(a),
        Ok(cli::Cmd::Open(a)) => open::run(a),
        Ok(cli::Cmd::Bench(b)) => bench::run(b, launched),
        #[cfg(feature = "fixtures")]
        Ok(cli::Cmd::FixtureServe(name, root)) => fixture::serve(&name, root),
        #[cfg(not(feature = "fixtures"))]
        Ok(cli::Cmd::FixtureServe(..)) => {
            eprintln!("doze-app fixture-serve: build with --features fixtures");
            ExitCode::from(2)
        }
        #[cfg(feature = "capture")]
        Ok(cli::Cmd::Shot(s)) => shot::run(*s),
        #[cfg(feature = "capture")]
        Ok(cli::Cmd::Said(home, doze)) => said::run(home, doze),
        #[cfg(not(feature = "capture"))]
        Ok(cli::Cmd::Shot(_) | cli::Cmd::Said(..)) => {
            eprintln!(
                "doze-app: this build has no offscreen capture (build with --features capture)"
            );
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!(
                "doze-app: {e}\n\nusage: doze-app [FOLDER | doze://…] [--show NAME] [--menu-bar] [--fixture NAME | --synth N]\n       doze-app shot --fixture NAME --screen library|tiles|list|map|grid|palette|help|instance|logs [--stack NAME] --mode dark|light --size WxH --out FILE\n                     [--select NAME] [--tab ID] [--filter TEXT] [--find-mode] [--level 0-3] [--hold PORT] [--density D]\n       doze-app bench [--fixture NAME | --synth N] [--idle SECONDS] [--display N] [--in-use] [--check [--budget MB]] [--logs [--follow SECONDS]]\n       doze-app <doze command> …   the doze CLI itself: status, logs, wake, … (doze-app help)"
            );
            ExitCode::from(2)
        }
    }
}
