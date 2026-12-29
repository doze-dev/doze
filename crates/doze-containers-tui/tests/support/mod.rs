//! The world of the snapshot tests: the engine and its five containers, as the
//! engine's own JSON (so a field the protocol gains later needs nothing here), and a screen to draw models on.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

pub(crate) mod group;
mod shelf;
#[allow(unused_imports)]
pub(crate) use shelf::*;

use doze_containers_client::control::{
    ContainerStatsView, ContainerView, DiskView, EngineView, Event, EventKind, StatsView,
};
use doze_containers_tui::{Cmd, Key, Model, Msg, update, view};
use doze_containers_view::Here;
use doze_containers_view::fold::Snapshot;
use doze_containers_view::{Invocation, Os};
use ratatui_core::backend::TestBackend;
use ratatui_core::terminal::Terminal;
use serde_json::{Value, json};

/// 6 Dec 2026, 17:00 UTC.
pub(crate) const NOW: u64 = 1_796_576_400_000;
pub(crate) const MIN: u64 = 60_000;

pub(crate) fn id(name: &str) -> String {
    format!("{name:0<64}").replace(['-', '_'], "0")
}

/// A container as the engine sends one; `more` is laid over the basics.
pub(crate) fn container(
    name: &str,
    phase: &str,
    ports: &[(u16, u16)],
    more: Value,
) -> ContainerView {
    let ports: Vec<Value> = ports
        .iter()
        .map(|(host, inside)| {
            json!({"host_ip": null, "host_port": {"Fixed": host}, "container_port": inside, "protocol": "Tcp"})
        })
        .collect();
    let mut v = json!({
        "id": id(name), "name": name, "image": "nginx", "phase": phase,
        "image_digest": format!("sha256:{}", "ab".repeat(32)),
        "created_ms": NOW - 24 * 60 * MIN, "started_ms": NOW - 41 * MIN,
        "request": {"ports": ports}, "sleep": {"rule": "default"},
    });
    if let (Some(base), Some(more)) = (v.as_object_mut(), more.as_object()) {
        for (k, val) in more {
            if k == "project" {
                base["request"]["labels"] = json!({"com.docker.compose.project": val});
                // As the engine says it.
                base.insert("owner".into(), json!({"kind": "compose", "project": val}));
            } else {
                base.insert(k.clone(), val.clone());
            }
        }
    }
    serde_json::from_value(v).unwrap()
}

pub(crate) fn db(slept_ago_ms: u64) -> ContainerView {
    container(
        "shop-db-1",
        "asleep",
        &[(5432, 5432)],
        json!({
            "project": "shop", "image": "postgres:17", "sleep": {"rule": "after", "idle_secs": 300},
            "names": [{"host": "db.shop.containers.doze", "ports": [5432]}],
            "slept_at_ms": NOW - slept_ago_ms, "last_memory_bytes": 64 << 20, "wakes": 7,
            "last_wake": {"cause": "published port 5432", "took_ms": 702, "at_ms": NOW - slept_ago_ms - 5 * MIN},
        }),
    )
}

pub(crate) fn tmp(ago_ms: u64) -> ContainerView {
    container(
        "build-tmp",
        "exited",
        &[],
        json!({"exit_code": 1, "started_ms": NOW - ago_ms - 60_000, "finished_ms": NOW - ago_ms}),
    )
}

/// Board tui-01's five.
pub(crate) fn containers() -> Vec<ContainerView> {
    vec![
        container(
            "shop-web-1",
            "running",
            &[(3000, 3000)],
            json!({"project": "shop", "image": "node:22-alpine",
                "names": [{"host": "web.shop.containers.doze", "port": 3000, "ports": [3000]}]}),
        ),
        container(
            "shop-api-1",
            "running",
            &[(8081, 8080)],
            json!({"project": "shop", "image": "acme/api:1",
                "names": [{"host": "api.shop.containers.doze", "ports": [8080]}]}),
        ),
        db(125 * MIN),
        container(
            "happy_kare",
            "running",
            &[(8080, 80)],
            json!({"started_ms": NOW - 2 * MIN}),
        ),
        tmp(180 * MIN),
    ]
}

pub(crate) fn engine(more: Value) -> EngineView {
    let mut v = json!({"vm": "awake", "running": 3, "version": "0.1.0", "wakes_in_ms": 410});
    if let (Some(base), Some(more)) = (v.as_object_mut(), more.as_object()) {
        base.extend(more.clone());
    }
    serde_json::from_value(v).unwrap()
}

pub(crate) fn awake() -> EngineView {
    engine(json!({"since_ms": NOW - 41 * MIN, "footprint_bytes": 1_181_116_006_u64}))
}

pub(crate) fn asleep() -> EngineView {
    engine(
        json!({"vm": "asleep", "running": 0, "since_ms": NOW - 192 * MIN, "daemon_bytes": 8_283_750}),
    )
}

pub(crate) fn disk() -> DiskView {
    serde_json::from_value(json!({
        "images_bytes": 10_522_669_875_u64, "containers_bytes": 1_288_490_188_u64, "volumes_bytes": 2_791_728_742_u64,
        "build_cache_bytes": 429_496_729, "logs_bytes": 92_274_688, "reclaimable_bytes": 6_120_328_397_u64,
    }))
    .unwrap()
}

pub(crate) fn stats() -> StatsView {
    let one = |name: &str, cpu: f64, mb: u64| ContainerStatsView {
        id: id(name),
        memory_bytes: mb << 20,
        cpu_usec: 0,
        cpu_percent: Some(cpu),
        pids: 1,
        net_rx_bytes: None,
        net_tx_bytes: None,
    };
    StatsView {
        footprint_bytes: None,
        containers: vec![
            one("shop-web-1", 2.1, 118),
            one("shop-api-1", 0.4, 60),
            one("happy_kare", 0.0, 9),
        ],
    }
}

pub(crate) fn event(kind: EventKind) -> Msg {
    Msg::Event(Event {
        seq: 1,
        at_ms: NOW,
        kind,
    })
}

/// A model driven by messages, with every command it asked for kept.
pub(crate) struct Run {
    pub(crate) model: Model,
    pub(crate) asked: Vec<Cmd>,
    /// What the view looks up by itself beside that: whether the engine is there, how much the volumes hold.
    pub(crate) looked: Vec<Cmd>,
    pub(crate) now: u64,
}

impl Run {
    pub(crate) fn new() -> Run {
        let mut model = Model::new(Invocation::DZC, Os::Mac, "0.1.0", false, NOW);
        // The boards are drawn on an arm64 machine, whatever machine runs the tests: an image built for another
        // architecture is marked, and which one that is must not depend on the host.
        model.arch = "arm64".into();
        // The Doze app holds the front door, as on most machines: a web container is its name alone.
        model.here = Here::Fronted;
        Run {
            model,
            asked: Vec::new(),
            looked: Vec::new(),
            now: NOW,
        }
    }

    /// Opened on `engine` holding `containers`.
    pub(crate) fn opened(engine: EngineView, containers: Vec<ContainerView>) -> Run {
        let mut run = Run::new();
        run.send(Self::snapshot(engine, containers));
        run
    }

    /// The engine read whole.
    pub(crate) fn snapshot(engine: EngineView, containers: Vec<ContainerView>) -> Msg {
        Msg::Snapshot(Box::new(Snapshot {
            engine,
            containers,
            images: Vec::new(),
            volumes: Vec::new(),
            disk: Some(disk()),
            reclaimable: None,
        }))
    }

    pub(crate) fn send(&mut self, msg: Msg) -> &mut Run {
        let model = std::mem::replace(
            &mut self.model,
            Model::new(Invocation::DZC, Os::Mac, "", false, 0),
        );
        let (model, cmds) = update(model, msg, self.now);
        self.model = model;
        for cmd in cmds {
            match cmd {
                Cmd::Knock | Cmd::Volumes => self.looked.push(cmd),
                cmd => self.asked.push(cmd),
            }
        }
        self
    }

    /// What the engine keeps changes to `s`, told as the engine tells it: each image and volume gone or new,
    /// then the disk.
    pub(crate) fn stock(&mut self, s: Stock) -> &mut Run {
        let mut told = Vec::new();
        for i in self.model.images.iter().filter(|i| !s.images.contains(i)) {
            told.push(EventKind::ImageRemoved {
                digest: i.digest.clone(),
            });
        }
        for v in self.model.volumes.iter().filter(|v| !s.volumes.contains(v)) {
            told.push(EventKind::VolumeRemoved {
                name: v.name.clone(),
            });
        }
        told.extend(s.images.into_iter().map(EventKind::Image));
        told.extend(s.volumes.into_iter().map(EventKind::Volume));
        told.push(EventKind::Disk {
            disk: s.disk,
            reclaimable: s.reclaimable,
        });
        for kind in told {
            self.send(event(kind));
        }
        self
    }

    /// Time passes, then a tick.
    pub(crate) fn after(&mut self, ms: u64) -> &mut Run {
        self.now += ms;
        self.send(Msg::Tick)
    }

    pub(crate) fn keys(&mut self, typed: &str) -> &mut Run {
        for c in typed.chars() {
            let key = match c {
                '\n' => Key::Enter,
                '\x1b' => Key::Esc,
                '\x7f' => Key::Backspace,
                c => Key::Char(c),
            };
            self.send(Msg::Key(key));
        }
        self
    }

    pub(crate) fn terminal(&self, width: u16, height: u16) -> Terminal<TestBackend> {
        let mut t = Terminal::new(TestBackend::new(width, height)).unwrap();
        t.draw(|f| view(&self.model, f)).unwrap();
        t
    }

    /// The screen as text, each row without the blanks at its end.
    pub(crate) fn text(&self, width: u16, height: u16) -> String {
        let t = self.terminal(width, height);
        let buf = t.backend().buffer();
        let mut out = String::new();
        for y in 0..height {
            let row: String = (0..width).map(|x| buf[(x, y)].symbol()).collect();
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }

    /// Holds the screen to `expected` (its rows, without the blanks at their ends), through ratatui's own
    /// comparison of buffers.
    ///
    /// `DOZE_BLESS=1` rewrites a differing screen in the test's own file instead, where its text stands there as
    /// it is given (no escapes): look at the diff before keeping it.
    #[track_caller]
    pub(crate) fn assert_screen(&self, width: u16, expected: &str) {
        if std::env::var_os("DOZE_BLESS").is_some() && self.bless(width, expected) {
            return;
        }
        self.held_screen(width, expected);
    }

    /// Writes the screen as drawn over `expected` in the calling test's file. Whether it could.
    #[track_caller]
    fn bless(&self, width: u16, expected: &str) -> bool {
        let wanted = expected.strip_prefix('\n').unwrap_or(expected);
        let height = u16::try_from(wanted.lines().count()).unwrap();
        let drawn = self.text(width, height);
        let drawn: Vec<&str> = drawn.lines().map(str::trim_end).collect();
        let drawn = drawn.join("\n");
        if drawn
            == wanted
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
        {
            return true;
        }
        // The caller's path is from the workspace's root; tests run in the crate's folder.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let file = root.join(std::panic::Location::caller().file());
        let Ok(source) = std::fs::read_to_string(&file) else {
            return false;
        };
        if source.matches(wanted).count() != 1 {
            return false;
        }
        std::fs::write(&file, source.replacen(wanted, &drawn, 1)).is_ok()
    }

    #[track_caller]
    fn held_screen(&self, width: u16, expected: &str) {
        let rows: Vec<&str> = expected
            .strip_prefix('\n')
            .unwrap_or(expected)
            .lines()
            .collect();
        let height = u16::try_from(rows.len()).unwrap();
        let w = usize::from(width);
        let padded: Vec<String> = rows.iter().map(|r| format!("{r:<w$}")).collect();
        let t = self.terminal(width, height);
        let got = self.text(width, height);
        assert!(
            padded.iter().all(|r| r.chars().count() == w),
            "a row of the expected screen is wider than {width}"
        );
        if got
            .lines()
            .map(str::trim_end)
            .ne(rows.iter().map(|r| r.trim_end()))
        {
            panic!(
                "the screen differs:\n--- drawn\n{got}--- expected\n{}",
                rows.join("\n")
            );
        }
        // The words, cell by cell, through ratatui's comparison of buffers; styles are held where they matter
        // (the tones test), so here they are taken off first.
        let mut drawn = t.backend().buffer().clone();
        drawn.set_style(drawn.area, ratatui_core::style::Style::reset());
        let mut expected = ratatui_core::buffer::Buffer::with_lines(padded);
        expected.set_style(expected.area, ratatui_core::style::Style::reset());
        assert_eq!(drawn, expected);
    }
}
