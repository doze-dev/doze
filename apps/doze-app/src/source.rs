//! Where the screens' data comes from: the doze-desk hub, always. A real run watches the stacks under the doze home;
//! `--fixture NAME` and `--synth N` (feature `fixtures`) put a fixture daemon on a real socket under a throwaway home
//! and route the hub to it, so a fixture screen goes through the same hub, protocol and folds as a live one.
//!
//! The hub's batches reach the app at most once a frame while the window shows. While it is hidden they still come,
//! once a second ([`HIDDEN`]), for the menu-bar item alone: the window is not told (it is gone, or not visible), so a
//! hidden window costs no redraws.

use std::path::PathBuf;
use std::time::Duration;

use doze_desk::{FRAME, Hub, Options, Policy, StackKey};

/// How often the menu-bar item hears of changes while the window is hidden.
pub(crate) const HIDDEN: Duration = Duration::from_secs(1);

/// What the app reads stacks from.
pub(crate) struct Source {
    pub(crate) hub: Hub,
    /// The stack to show first, when the source knows (a fixture's).
    pub(crate) first: Option<StackKey>,
    /// Where the stopped stacks' shapes and the machine's report come from.
    pub(crate) facts: crate::facts::Mode,
    /// A fixture's daemon and home, kept for as long as the source lives.
    #[cfg(feature = "fixtures")]
    _fixture: Option<crate::fixture::Fixture>,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source")
            .field("first", &self.first)
            .finish_non_exhaustive()
    }
}

/// The hub's pace: a frame while shown; while hidden, once a second, for the tray.
pub(crate) fn policy() -> Policy {
    Policy {
        every: FRAME,
        hidden: Some(HIDDEN),
    }
}

impl Source {
    /// Every stack under the doze home.
    pub(crate) fn live(
        home: PathBuf,
        engine: Option<doze_desk::containers::EngineState>,
    ) -> Source {
        let mut o = Options::new(home);
        o.policy = policy();
        o.engine = match engine {
            // A shot's engine by fixture over real stacks: the engine is the one part a throwaway home cannot run.
            Some(state) => doze_desk::EngineSource::Fixed(Box::new(state)),
            None => doze_desk::EngineSource::under(&o.home),
        };
        o.folders = doze_desk::Reader::threads();
        o.keeper = Some(std::sync::Arc::new(crate::keeper::Daemon::default()));
        // The machine's files, watched: doctor, the status line's docker and About read again when theirs change.
        o.spots = Some(doze_desk::Spots {
            newest: vec![o.home.join(doze_cli::update::FILE)],
            ..doze_desk::Spots::here(&o.home)
        });
        Source {
            hub: Hub::start(o),
            first: None,
            facts: crate::facts::Mode::Live(crate::facts::find_doze()),
            #[cfg(feature = "fixtures")]
            _fixture: None,
        }
    }

    /// One of the Go fixture hubs (`market`, `shop`, `crash`, …), or a synthetic stack of `synth` instances.
    /// `engine` names the containers engine's state (a desk fixture); without it there is no engine.
    #[cfg(feature = "fixtures")]
    pub(crate) fn fixture(
        name: &str,
        synth: Option<usize>,
        engine: Option<&str>,
    ) -> anyhow::Result<Source> {
        let f = crate::fixture::Fixture::start(name, synth)?;
        let mut o = f.options();
        o.policy = policy();
        if let Some(name) = engine {
            let state = doze_desk::containers::fixtures::named(name)
                .ok_or_else(|| anyhow::anyhow!("--engine: no fixture named {name}"))?;
            o.engine = doze_desk::EngineSource::Fixed(Box::new(state));
            // A move's frame is drawn at its own moment: the clock stands still, or the seconds the app takes to
            // start would be read as a wait (a frame 210 ms into a wake would say "usually 0.4 s").
            if name.starts_with("move-") {
                o.clock = doze_desk::Clock::fixed(
                    std::time::UNIX_EPOCH
                        + std::time::Duration::from_millis(doze_desk::containers::fixtures::NOW),
                );
            }
        }
        let first = f.key.clone();
        Ok(Source {
            hub: Hub::start(o),
            first,
            facts: crate::facts::Mode::Fixture,
            _fixture: Some(f),
        })
    }
}

#[cfg(feature = "fixtures")]
impl Source {
    /// [`Source::fixture`] `name`, its containers engine `engine` (a test's scripted engine on a real socket).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn fixture_on(
        name: &str,
        engine: doze_desk::EngineSource,
    ) -> anyhow::Result<Source> {
        let f = crate::fixture::Fixture::start(name, None)?;
        let mut o = f.options();
        o.policy = policy();
        o.engine = engine;
        let first = f.key.clone();
        Ok(Source {
            hub: Hub::start(o),
            first,
            facts: crate::facts::Mode::Fixture,
            _fixture: Some(f),
        })
    }

    /// [`Source::fixture`] `name`, its projects' folders read by `folders` (a test's stand-in for a slow disk).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn fixture_reading(
        name: &str,
        folders: doze_desk::Reader,
    ) -> anyhow::Result<Source> {
        let f = crate::fixture::Fixture::start(name, None)?;
        let mut o = f.options();
        o.policy = policy();
        o.folders = folders;
        o.every = Duration::from_millis(50);
        let first = f.key.clone();
        Ok(Source {
            hub: Hub::start(o),
            first,
            facts: crate::facts::Mode::Fixture,
            _fixture: Some(f),
        })
    }

    /// Has the fixture daemon send a frame, as a daemon does when something happens (`bench --logs`).
    pub(crate) fn push(&self, f: &doze_control::Frame) {
        if let Some(fx) = &self._fixture {
            fx.push(f);
        }
    }

    /// Waits (a moment of the wall clock at most) until a push of `f` reaches the hub: the daemon has a stream that
    /// asked for it and has played that stream its script. A page that starts watching a topic has the hub open a new
    /// stream on its own threads, and a frame pushed before that stream is held is dropped by the daemon, never
    /// late; so a test pushes only after this says yes. Whether it does within ten seconds.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn ready_for(&self, f: &doze_control::Frame) -> bool {
        let Some(fx) = &self._fixture else {
            return false;
        };
        let start = std::time::Instant::now();
        while fx.takes(f) == 0 {
            if start.elapsed() > Duration::from_secs(10) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    /// How many lines the hub's ring holds once its logs stream has played the fixture's script (0 without one).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn script_lines(&self) -> usize {
        self._fixture
            .as_ref()
            .map_or(0, crate::fixture::Fixture::lines)
    }

    /// What the fixture daemon was asked, in order (none without one).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn requests(&self) -> Vec<doze_control::Request> {
        self._fixture
            .as_ref()
            .map(crate::fixture::Fixture::requests)
            .unwrap_or_default()
    }

    /// What doze's own daemon for the shared containers was asked, as `op block` (`sleep postgres-18`).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn asked_of_shared(&self) -> Vec<String> {
        let asked = self._fixture.as_ref().map(|f| f.asked_of_shared());
        asked
            .unwrap_or_default()
            .into_iter()
            .filter(|r| {
                doze_control::Verb::parse(&r.op).is_some()
                    || r.op == doze_control::Op::Remove.as_str()
            })
            .map(|r| {
                let agreed = r
                    .agreed
                    .map_or_else(String::new, |a| format!(": {}", a.join(", ")));
                let gone: String = r
                    .release
                    .iter()
                    .filter_map(|dir| std::path::Path::new(dir).file_name())
                    .map(|n| format!(", without {}", n.display()))
                    .collect();
                format!("{} {}{agreed}{gone}", r.op, r.db)
            })
            .collect()
    }

    /// Moves the hub's clock on by `ms`, as the app's own (faked) time moves in a test.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn skew(&self, ms: u64) {
        if let Some(fx) = &self._fixture {
            fx.skew(ms);
        }
    }

    /// Has the fixture daemon send its meters now and waits (a moment of the wall clock at most) until the hub has
    /// them, so a daemon that is not stale stays fresh in a test's time; whether it sent any.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn beat(&self) -> bool {
        let Some(fx) = &self._fixture else {
            return false;
        };
        let Some(key) = &self.first else {
            return false;
        };
        let last = || self.hub.stack(key).and_then(|s| s.link.last_frame);
        let before = last();
        // Only a stream that asked for the meters gets them.
        if !self.hub.stack(key).is_some_and(|s| s.metered) || !fx.beat() {
            return false;
        }
        let start = std::time::Instant::now();
        while last() == before && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// Waits (a few seconds of the wall clock at most) until the stack is settled: metered (the window's meters
    /// subscription taken up by the stack's thread, and its stream's first meters in, so the daemon is playing to it),
    /// every stream's script played by the fixture daemon, and its last frame taken in by the hub. Then holds the hub's clock at that frame, so from here it moves with the test's time
    /// alone; whether it settled.
    ///
    /// A window opened on a fixture reads it at once, and on a loaded machine that read raced the stack (CI and local
    /// runs, 2026-12-11/12): the hub not yet metered, so no wake was set for the daemon going quiet; or the script's
    /// tail not yet in, so the page changed under a test that counted its frames; and the hub's clock ran on with the
    /// wall clock, which a test's time does not follow. A test has no batches to read the window again (the app's
    /// `app::take`), so it reads it once this returns (`shell::tests::settle`).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn settled(&self) -> bool {
        let (Some(fx), Some(key)) = (&self._fixture, &self.first) else {
            return false;
        };
        let last = || self.hub.stack(key).and_then(|s| s.link.last_frame);
        let metered = || {
            self.hub
                .stack(key)
                .is_some_and(|s| s.metered && !s.series.is_empty())
        };
        let start = std::time::Instant::now();
        let (mut seen, mut since) = (last(), std::time::Instant::now());
        while start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
            let now = last();
            if now != seen {
                (seen, since) = (now, std::time::Instant::now());
            } else if metered()
                && fx.played()
                && since.elapsed() >= Duration::from_millis(100)
                && let Some(at) = now
            {
                fx.hold(at);
                return true;
            }
        }
        false
    }

    /// One second of a live stack from the fixture daemon (`Fixture::live`), waiting (a moment of the wall clock at
    /// most) until the hub has it.
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn live_second(&self, n: u64) -> bool {
        let (Some(fx), Some(key)) = (&self._fixture, &self.first) else {
            return false;
        };
        let last = || self.hub.stack(key).and_then(|s| s.link.last_frame);
        let before = last();
        if !self.hub.stack(key).is_some_and(|s| s.metered) || !fx.live(n) {
            return false;
        }
        let start = std::time::Instant::now();
        while last() == before && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// The verbs the fixture daemon was asked, as `op target` (`sleep db`).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn verbs(&self) -> Vec<String> {
        self._fixture
            .as_ref()
            .map(crate::fixture::Fixture::requests)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| doze_control::Verb::parse(&r.op).is_some())
            .map(|r| format!("{} {}", r.op, r.db))
            .collect()
    }
}
