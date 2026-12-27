#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::container;
use doze_containers_proto::control::Sleep;
use doze_runspec::{HostPort, PortMapping, Protocol};

const NOW: u64 = 1_796_374_800_000;
const DZC: Invocation = Invocation::DZC;

fn publish(mut c: Container, host: u16, inside: u16) -> Container {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(host),
        container_port: inside,
        protocol: Protocol::Tcp,
    });
    c
}

fn compose(mut c: Container, project: &str) -> Container {
    crate::container::tests::compose(&mut c, project);
    c
}

fn db() -> Container {
    let mut db = compose(container("shop-db-1", ContainerPhase::Asleep), "shop");
    db.slept_at_ms = Some(NOW - 125 * 60_000);
    db.last_memory_bytes = Some(64 << 20);
    db.sleep = Sleep::After(300);
    db.wakes = 7;
    db.image = "postgres:17".into();
    db.hostname = Some("db.shop.containers.doze".into());
    db.last_wake = Some(wake("published port 5432", 702, NOW - 130 * 60_000));
    publish(db, 5432, 5432)
}

fn world() -> Vec<Container> {
    let mut web = publish(
        compose(container("shop-web-1", ContainerPhase::Running), "shop"),
        3000,
        3000,
    );
    web.image = "node:22-alpine".into();
    web.names = vec![doze_containers_proto::control::NameView {
        host: "web.shop.containers.doze".into(),
        port: Some(3000),
        ..Default::default()
    }];
    let mut tmp = container("build-tmp", ContainerPhase::Exited);
    tmp.exit_code = Some(1);
    tmp.started_ms = Some(NOW - 4 * 3_600_000);
    tmp.finished_ms = Some(NOW - 3 * 3_600_000);
    let mut kare = publish(container("happy_kare", ContainerPhase::Running), 8080, 80);
    kare.started_ms = Some(NOW - 120_000);
    vec![kare, tmp, db(), web]
}

fn sample(c: &Container, cpu: f64, mb: u64) -> ContainerStatsView {
    ContainerStatsView {
        id: c.id.clone(),
        memory_bytes: mb << 20,
        cpu_usec: 0,
        cpu_percent: Some(cpu),
        pids: 1,
        net_rx_bytes: None,
        net_tx_bytes: None,
    }
}

fn engine(vm: VmPhase) -> EngineView {
    EngineView {
        seq: None,
        vm,
        step: None,
        problem: None,
        footprint_bytes: 0,
        running: 0,
        sleeps_at_ms: None,
        version: "0.1.0".into(),
        wakes_in_ms: Some(410),
        warm_bytes: None,
        last_reclaim: None,
        since_ms: None,
        last_wake: None,
        needs_you: Vec::new(),
        daemon_bytes: None,
        connect_wakes_in_ms: None,
        warm_secs: None,
        slept_because: None,
    }
}

fn table<'a>(
    all: &'a [Container],
    stats: &'a [ContainerStatsView],
    filter: &'a str,
    sort: Sort,
) -> Vec<Group> {
    groups(&Table {
        containers: all,
        stats,
        stopping: &[],
        filter,
        sort,
        inv: &DZC,
        now_ms: NOW,
        here: Here::Fronted,
    })
}

fn cells(r: &TopRow) -> Vec<String> {
    Column::ALL
        .iter()
        .map(|c| r.cell(*c, false).plain())
        .collect()
}

/// Board tui-01: projects first by name, the containers on their own last; a row says what the list says and
/// adds the sample, the wakes and what last woke it.
#[test]
fn the_table_groups_projects_then_the_rest_and_a_row_says_why_it_last_woke() {
    let all = world();
    let stats = [sample(&all[3], 2.1, 118), sample(&all[2], 9.0, 1)];
    let g = table(&all, &stats, "", Sort::default());
    let headings: Vec<&str> = g.iter().map(|g| g.heading.as_str()).collect();
    assert_eq!(headings, ["shop · compose", "on their own"]);
    assert_eq!(
        cells(&g[0].rows[1]),
        [
            "shop-web-1",
            "awake",
            "2.1%",
            "118 MB",
            "web.shop.containers.doze",
            "-",
            "-",
            "41m"
        ]
    );
    // A sample for a container that sleeps is not its memory: it holds nothing, and says what it held.
    assert_eq!(
        cells(&g[0].rows[0]),
        [
            "shop-db-1",
            "asleep",
            "-",
            "[64 MB]",
            "db.shop.containers.doze:5432",
            "7",
            "a connection 702 ms",
            "2h5m"
        ]
    );
    assert_eq!(
        cells(&g[1].rows[0]),
        ["build-tmp", "exited (1)", "-", "-", "-", "-", "-", "3h"]
    );
    assert!(g[0].rows[0].dim() && g[1].rows[0].dim() && !g[0].rows[1].dim());
    assert_eq!(g[0].rows[1].cell(Column::Address, true).plain(), "web…");
}

/// Board tui-04: words narrow by name, image, project, port or state, all at once; number keys sort.
#[test]
fn a_filter_takes_every_word_and_a_number_key_sorts_then_turns_round() {
    let all = world();
    let g = table(&all, &[], "asleep shop", Sort::default());
    assert_eq!((g.len(), g[0].rows.len()), (1, 1));
    assert_eq!(g[0].rows[0].row.name, "shop-db-1");
    assert_eq!(
        table(&all, &[], "8080", Sort::default())[0].rows[0]
            .row
            .name,
        "happy_kare"
    );
    assert_eq!(table(&all, &[], "NGINX exited", Sort::default()).len(), 1);
    assert!(table(&all, &[], "nothing-has-this", Sort::default()).is_empty());
    assert_eq!(filter_count(1, 5), "1 of 5 · esc clears");

    let stats = [sample(&all[3], 2.1, 118)];
    let by = |s: Sort| -> Vec<String> {
        table(&all, &stats, "", s)[0]
            .rows
            .iter()
            .map(|r| r.row.name.clone())
            .collect()
    };
    let cpu = Sort::default().pressed(Column::of_key('3').unwrap());
    assert_eq!(by(cpu), ["shop-web-1", "shop-db-1"]);
    assert_eq!(by(cpu.pressed(Column::Cpu)), ["shop-db-1", "shop-web-1"]);
    assert_eq!(
        by(Sort::default().pressed(Column::Wakes)),
        ["shop-db-1", "shop-web-1"]
    );
    assert_eq!(
        (Column::of_key('8'), Column::of_key('9')),
        (Some(Column::For), None)
    );
    assert_eq!(Column::of_key('0'), None);
}

/// Board tui-14: a narrow window gives columns up in one order and then cuts each address's zone; it never wraps.
#[test]
fn a_narrow_window_drops_columns_in_a_fixed_order() {
    let all = world();
    let g = table(&all, &[], "", Sort::default());
    let titles = |w: usize| -> (Vec<&str>, bool) {
        let s = shape(&g, w);
        let total = MARGIN + s.columns.iter().map(|c| c.1).sum::<usize>();
        assert!(total <= w || s.narrow, "{w}: {total}");
        (s.columns.iter().map(|c| c.0.title()).collect(), s.narrow)
    };
    let all_of_them = [
        "NAME",
        "STATE",
        "CPU",
        "MEM",
        "ADDRESS",
        "WAKES",
        "LAST WOKE BY",
        "IN STATE",
    ];
    assert_eq!(titles(120), (all_of_them.to_vec(), false));
    // The widest state here is the view's `exited (1)`: every column takes 117 (the widest address is `db.shop.containers.doze:5432`).
    assert_eq!(titles(117).0.len(), 8);
    assert_eq!(
        titles(116).0,
        [
            "NAME",
            "STATE",
            "CPU",
            "MEM",
            "ADDRESS",
            "LAST WOKE BY",
            "IN STATE"
        ]
    );
    assert_eq!(
        titles(103).0,
        [
            "NAME",
            "STATE",
            "MEM",
            "ADDRESS",
            "LAST WOKE BY",
            "IN STATE"
        ]
    );
    assert_eq!(
        titles(101).0,
        ["NAME", "STATE", "MEM", "ADDRESS", "LAST WOKE BY"]
    );
    assert_eq!(titles(77), (vec!["NAME", "STATE", "MEM", "ADDRESS"], false));
    assert_eq!(titles(60), (vec!["NAME", "STATE", "MEM", "ADDRESS"], true));
}

/// A dozing container still holds its memory: it is counted by itself, and what it holds is said.
#[test]
fn the_dozing_ones_are_counted_by_themselves_with_what_they_hold() {
    let mut all = world();
    all[0].phase = ContainerPhase::Dozing;
    let mut e = engine(VmPhase::Awake);
    e.running = 2;
    let stats = [sample(&all[3], 2.1, 118), sample(&all[0], 0.0, 69)];
    let said = summary(&all, &stats, Some(&e), None, (Os::Mac, NOW)).plain();
    assert_eq!(
        said,
        " 1 awake · 1 dozing · 1 asleep · 1 failed     memory 187 MB (69 MB dozing)"
    );
    // The app's list head has the dozing under its filter Asleep.
    let app = list::summary(&all).plain();
    assert!(app.starts_with("1 awake · 2 asleep · 1 failed"), "{app}");
}

/// Boards tui-01, 02 and 03: the header and the line under it, through a sleep and a wake.
#[test]
fn the_header_and_the_counts_follow_the_engine() {
    let all = world();
    let mut e = engine(VmPhase::Awake);
    e.since_ms = Some(NOW - 41 * 60_000);
    e.footprint_bytes = 1_181_116_006;
    e.running = 2;
    let head = |e: &EngineView, woke| {
        let turning = NOW - e.since_ms.unwrap_or(NOW);
        header(e, woke, &all, &DZC, (NOW, turning)).plain()
    };
    assert_eq!(head(&e, None), " dzc   ● awake 41m · VM 1.1 GB");
    let disk = DiskView {
        images_bytes: 14 << 30,
        reclaimable_bytes: 6_120_328_397,
        ..DiskView::default()
    };
    let stats = [sample(&all[3], 2.1, 118), sample(&all[0], 0.0, 69)];
    let counts = |e: &EngineView, stats: &[ContainerStatsView]| {
        summary(&all, stats, Some(e), Some(&disk), (Os::Mac, NOW)).plain()
    };
    assert_eq!(
        counts(&e, &stats),
        " 2 awake · 1 asleep · 1 failed     memory 187 MB     disk 14 GB (5.7 GB reclaimable)"
    );

    let mut asleep = engine(VmPhase::Asleep);
    asleep.since_ms = Some(NOW - 192 * 60_000);
    asleep.daemon_bytes = Some(8_283_750);
    assert_eq!(head(&asleep, None), " dzc   · asleep 3h12m · 7.9 MB");
    assert_eq!(
        counts(&asleep, &[]),
        " 2 awake · 1 asleep · 1 failed     wakes in about 0.4 s on this Mac"
    );

    let mut waking = engine(VmPhase::Waking);
    waking.since_ms = Some(NOW - 210);
    waking.step = Some("boot".into());
    assert_eq!(head(&waking, None), " dzc   ◞ waking · boot");
    waking.step = Some("mounts".into());
    waking.since_ms = Some(NOW - 430);
    assert_eq!(head(&waking, None), " dzc   ◜ waking · mounts");

    let woke = wake("control: engine.wake", 431, NOW);
    let mut fresh = engine(VmPhase::Awake);
    fresh.since_ms = Some(NOW);
    fresh.footprint_bytes = 196 << 20;
    fresh.sleeps_at_ms = Some(NOW + 30 * 60_000);
    assert_eq!(
        head(&fresh, Some((&woke, None))),
        " dzc   ● awake 0s · VM 196 MB · woke in 431 ms for dzc wake"
    );
    assert_eq!(
        counts(&fresh, &[]),
        " 2 awake · 1 asleep · 1 failed     sleeps in 30:00 unless something runs"
    );
    assert_eq!(
        (clock(252_000), clock(3_723_000), clock(999)),
        ("4:12".into(), "1:02:03".into(), "0:00".into())
    );
    assert_eq!(
        (ring(0), ring(100), ring(399), ring(400)),
        ("◜", "◝", "◟", "◜")
    );

    let (first, second) = not_answering("the engine's socket is gone", &DZC);
    assert_eq!(
        first.plain(),
        " dzc   ! not answering · the engine's socket is gone"
    );
    assert_eq!(
        second.plain(),
        " trying again by itself · r tries now · start it: dzc wake · check: dzc doctor"
    );
}

/// Board tui-02: the legend offers only what can be done now, and waking in words.
#[test]
fn the_legend_shows_only_what_is_possible() {
    let all = world();
    let said = |e: Option<&EngineView>, c: Option<&Container>| -> Vec<String> {
        legend(e, c, e.is_some(), 0, Here::Fronted)
            .iter()
            .map(|k| format!("{} {}", k.key, k.does))
            .collect()
    };
    let asleep = engine(VmPhase::Asleep);
    assert_eq!(
        said(Some(&asleep), Some(&all[2])),
        [
            "w wake the engine",
            "⏎ wake shop-db-1",
            "l logs",
            "s shell (wakes it)",
            "d details",
            "x stop",
            "R restart",
            "c copy address",
            "/ filter",
            ": go to",
            "? keys",
            "q quit"
        ]
    );
    let awake = engine(VmPhase::Awake);
    assert_eq!(
        said(Some(&awake), Some(&all[3]))[0],
        "⏎ open web.shop.containers.doze"
    );
    assert_eq!(
        said(Some(&awake), Some(&all[1])),
        [
            "⏎ start",
            "l logs",
            "d details",
            "⌫ remove",
            "/ filter",
            ": go to",
            "? keys",
            "q quit"
        ]
    );
    assert_eq!(said(None, Some(&all[2]))[0], "r try again");
    assert_eq!(said(Some(&engine(VmPhase::Failed)), None)[0], "r try again");
}

/// A kept wake with no stages and no client.
fn wake(cause: &str, took_ms: u64, at_ms: u64) -> WakeView {
    WakeView {
        cause: cause.into(),
        took_ms,
        stages: Vec::new(),
        at_ms,
        client: None,
    }
}
