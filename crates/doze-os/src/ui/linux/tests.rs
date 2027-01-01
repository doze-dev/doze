//! The tray against a real bus (a private `dbus-daemon`) and a scripted watcher on it, and the parts that need none.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use futures_lite::StreamExt as _;
use zbus::message::{Message, Type};
use zbus::zvariant::{OwnedValue, Structure, Value};
use zbus::{Connection, MessageStream, block_on};

use super::super::{Icon, Icons, MenuEntry, TrayEvent, TrayIcon};
use super::absence::Absence;
use super::menu::Menu;
use super::watch::{Ask, Watch};
use super::{Tray, item, picture};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const SOON: Duration = Duration::from_secs(10);
/// Long enough for a message to have come if one was coming.
const QUIET: Duration = Duration::from_millis(300);
/// How long a tray may be missing, in these tests.
const GRACE: Duration = Duration::from_millis(600);

/// A PNG of `w` × `h` black pixels, the top left one clear.
fn png(w: u32, h: u32) -> &'static [u8] {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    let mut px = [0, 0, 0, 255].repeat((w * h) as usize);
    px[3] = 0;
    e.write_header().unwrap().write_image_data(&px).unwrap();
    out.leak()
}

fn icons() -> Icons {
    Icons {
        calm: Icon {
            x1: png(13, 20),
            x2: png(26, 40),
        },
        alert: Icon {
            x1: png(15, 20),
            x2: png(30, 40),
        },
    }
}

fn menu() -> Vec<MenuEntry> {
    vec![
        MenuEntry::Header("Needs you".into()),
        MenuEntry::item(0x1_0000, "Open my_shop", "d"),
        MenuEntry::Separator,
        MenuEntry::Submenu {
            title: "blog".into(),
            entries: vec![
                MenuEntry::Note("2 awake".into()),
                MenuEntry::item(0x1_0001, "Sleep", ""),
            ],
        },
    ]
}

/// A bus of the test's own, gone with it.
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Bus {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon runs (the package dbus-daemon, or dbus)");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Bus {
            daemon,
            address: address.trim().to_owned(),
        }
    }

    fn connect(&self) -> Connection {
        block_on(async {
            zbus::connection::Builder::address(self.address.as_str())
                .unwrap()
                .build()
                .await
                .unwrap()
        })
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// How a watcher answers.
#[derive(Clone, Copy)]
struct Manner {
    refuses: bool,
    /// What it says of a host; `None` when it does not know the question.
    host: Option<bool>,
}

const GOOD: Manner = Manner {
    refuses: false,
    host: Some(true),
};

/// A desktop's tray: owns the watcher's name, and answers in its manner until dropped.
struct Watcher {
    conn: Connection,
    /// The items that registered, by the name they gave.
    items: Receiver<String>,
}

impl Watcher {
    fn on(bus: &Bus, manner: Manner) -> Watcher {
        let conn = bus.connect();
        let (tx, items) = channel();
        let mut calls = MessageStream::from(&conn);
        let c = conn.clone();
        std::thread::spawn(move || {
            block_on(async {
                while let Some(Ok(m)) = calls.next().await {
                    let h = m.header();
                    if m.message_type() != Type::MethodCall {
                        continue;
                    }
                    match (h.member().unwrap().as_str(), manner.host) {
                        ("RegisterStatusNotifierItem", _) => {
                            // As a real one may: it looks at the item before it answers.
                            let name: String = m.body().deserialize().unwrap();
                            let look: Result<Message, _> = c
                                .call_method(
                                    Some(name.as_str()),
                                    item::PATH,
                                    Some("org.freedesktop.DBus.Properties"),
                                    "GetAll",
                                    &(item::FACE,),
                                )
                                .await;
                            assert!(look.is_ok(), "{look:?}");
                            if manner.refuses {
                                let no = "org.freedesktop.DBus.Error.AccessDenied";
                                c.reply_error(&h, no, &"no").await.unwrap();
                            } else {
                                c.reply(&h, &()).await.unwrap();
                            }
                            let _ = tx.send(name);
                        }
                        ("Get", Some(host)) => c.reply(&h, &Value::from(host)).await.unwrap(),
                        _ => {
                            let no = "org.freedesktop.DBus.Error.UnknownProperty";
                            c.reply_error(&h, no, &"no").await.unwrap();
                        }
                    }
                }
            });
        });
        block_on(conn.request_name(WATCHER)).unwrap();
        Watcher { conn, items }
    }

    fn leave(self) -> Connection {
        block_on(self.conn.release_name(WATCHER)).unwrap();
        self.conn
    }
}

/// The tray under test, with what it told the app.
struct Seen {
    tray: Tray,
    events: Receiver<TrayEvent>,
    picks: Receiver<u32>,
}

fn tray(bus: &Bus) -> Seen {
    tray_at(&bus.address)
}

fn tray_at(address: &str) -> Seen {
    let (tx, picks) = channel();
    let (etx, events) = channel();
    let tray = Tray::on(
        Some(address.to_owned()),
        GRACE,
        icons(),
        "doze",
        &menu(),
        Box::new(move |id| tx.send(id).unwrap()),
    )
    .unwrap();
    tray.listen(Box::new(move |e| etx.send(e).unwrap()));
    Seen {
        tray,
        events,
        picks,
    }
}

impl Seen {
    fn hears(&self, want: TrayEvent) {
        assert_eq!(self.events.recv_timeout(SOON), Ok(want));
        match want {
            TrayEvent::Shown => assert!(self.tray.is_shown()),
            TrayEvent::Gone => assert!(!self.tray.is_shown()),
            TrayEvent::Clicked => {}
        }
    }

    fn hears_nothing(&self) {
        let more = self.events.recv_timeout(QUIET);
        assert!(more.is_err(), "{more:?}");
    }
}

/// The desktop's side of an item: calls to it, and its signals.
struct Desktop {
    conn: Connection,
    item: String,
}

impl Desktop {
    fn call<B>(&self, path: &str, interface: &str, member: &str, body: &B) -> zbus::Result<Message>
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    {
        let to = Some(self.item.as_str());
        block_on(
            self.conn
                .call_method(to, path, Some(interface), member, body),
        )
    }

    fn menu<B>(&self, member: &str, body: &B) -> zbus::Result<Message>
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.call(item::MENU_PATH, item::MENU, member, body)
    }

    fn prop(&self, path: &str, interface: &str, name: &str) -> OwnedValue {
        let m = self
            .call(
                path,
                "org.freedesktop.DBus.Properties",
                "Get",
                &(interface, name),
            )
            .unwrap();
        m.body().deserialize::<OwnedValue>().unwrap()
    }

    /// The menu read as a desktop reads it: `(number, label or type)` in order, with each submenu's lines after it.
    fn read(&self) -> Vec<(i32, String)> {
        fn walk(node: &Structure<'_>, out: &mut Vec<(i32, String)>) {
            let f = node.fields();
            let id = i32::try_from(&f[0]).unwrap();
            let props: std::collections::HashMap<String, Value<'_>> =
                f[1].try_clone().unwrap().try_into().unwrap();
            let word = |k: &str| {
                props
                    .get(k)
                    .map(|v| String::try_from(v.try_clone().unwrap()).unwrap())
            };
            let dim = if props.contains_key("enabled") {
                " (off)"
            } else {
                ""
            };
            if let Some(w) = word("label").or_else(|| word("type")) {
                out.push((id, format!("{w}{dim}")));
            }
            let Value::Array(under) = &f[2] else { panic!() };
            for v in under.iter() {
                let Value::Value(v) = v else { panic!("{v:?}") };
                let Value::Structure(s) = &**v else { panic!() };
                walk(s, out);
            }
        }
        let m = self
            .menu("GetLayout", &(0i32, -1i32, Vec::<&str>::new()))
            .unwrap();
        let body = m.body();
        let reply: Structure<'_> = body.deserialize().unwrap();
        let Value::Structure(root) = &reply.fields()[1] else {
            panic!()
        };
        let mut out = Vec::new();
        walk(root, &mut out);
        out
    }

    fn event(&self, id: i32, what: &str) {
        self.menu("Event", &(id, what, Value::from(0i32), 0u32))
            .unwrap();
    }

    /// Hears the item's signals from now on.
    fn signals(&self) -> Receiver<String> {
        let rule = zbus::MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(self.item.as_str())
            .unwrap()
            .build();
        let mut s = block_on(MessageStream::for_match_rule(rule, &self.conn, None)).unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            block_on(async {
                while let Some(Ok(m)) = s.next().await {
                    if tx.send(m.header().member().unwrap().to_string()).is_err() {
                        return;
                    }
                }
            });
        });
        rx
    }
}

/// A bus with a good watcher and the tray on it.
fn shown() -> (Bus, Watcher, Seen, Desktop) {
    let bus = Bus::start();
    let watcher = Watcher::on(&bus, GOOD);
    let seen = tray(&bus);
    seen.hears(TrayEvent::Shown);
    let item = watcher.items.recv_timeout(SOON).unwrap();
    let desktop = Desktop {
        conn: bus.connect(),
        item,
    };
    (bus, watcher, seen, desktop)
}

#[test]
fn the_item_shows_once_a_watcher_accepts_it_and_goes_and_comes_with_it() {
    let (bus, watcher, seen, _) = shown();
    // A panel that restarts is no news, though the item does not show meanwhile.
    let _still_connected = watcher.leave();
    seen.hears_nothing();
    assert!(!seen.tray.is_shown());
    let again = Watcher::on(&bus, GOOD);
    seen.hears(TrayEvent::Shown);
    let _still_connected = again.leave();
    seen.hears(TrayEvent::Gone);
    let again = Watcher::on(&bus, GOOD);
    seen.hears(TrayEvent::Shown);
    again.items.recv_timeout(SOON).unwrap();
    // The other way to leave: the desktop's process ends.
    block_on(again.conn.close()).unwrap();
    seen.hears(TrayEvent::Gone);
}

#[test]
fn with_no_watcher_nothing_shows_until_one_comes() {
    let bus = Bus::start();
    let seen = tray(&bus);
    seen.hears_nothing();
    assert!(!seen.tray.is_shown());
    seen.hears(TrayEvent::Gone);
    seen.hears_nothing();
    let _watcher = Watcher::on(&bus, GOOD);
    seen.hears(TrayEvent::Shown);
}

#[test]
fn a_watcher_that_refuses_shows_nothing_and_the_next_one_is_asked() {
    let bus = Bus::start();
    let no = Watcher::on(
        &bus,
        Manner {
            refuses: true,
            ..GOOD
        },
    );
    let seen = tray(&bus);
    no.items.recv_timeout(SOON).unwrap();
    seen.hears_nothing();
    let _c = no.leave();
    let _yes = Watcher::on(&bus, GOOD);
    seen.hears(TrayEvent::Shown);
}

#[test]
fn a_watcher_with_no_host_draws_nothing_until_a_host_comes() {
    let bus = Bus::start();
    let w = Watcher::on(
        &bus,
        Manner {
            host: Some(false),
            ..GOOD
        },
    );
    let seen = tray(&bus);
    w.items.recv_timeout(SOON).unwrap();
    seen.hears_nothing();
    let _c = w.leave();
    // One that does not know the question draws its own.
    let _w = Watcher::on(&bus, Manner { host: None, ..GOOD });
    seen.hears(TrayEvent::Shown);
}

#[test]
fn no_bus_means_no_tray() {
    let t = Tray::on(
        Some("unix:path=/nowhere/doze-test".into()),
        GRACE,
        icons(),
        "doze",
        &[],
        Box::new(|_| {}),
    )
    .unwrap();
    std::thread::sleep(QUIET);
    assert!(!t.is_shown());
    let (tx, events) = channel();
    t.listen(Box::new(move |e| tx.send(e).unwrap()));
    assert_eq!(events.recv_timeout(SOON), Ok(TrayEvent::Gone));
}

/// Where the bus listens.
fn socket_of(bus: &Bus) -> std::os::unix::net::SocketAddr {
    use std::os::linux::net::SocketAddrExt as _;
    use std::os::unix::net::SocketAddr;

    let at = bus.address.split([':', ',']).nth(1).unwrap();
    match at.split_once('=').unwrap() {
        ("path", p) => SocketAddr::from_pathname(p),
        (_, name) => SocketAddr::from_abstract_name(name),
    }
    .unwrap()
}

/// Sends `to` a call with a flag that no version of D-Bus has, as any program on the bus can: zbus 5 then reads no more.
fn send_what_nobody_knows(bus: &Bus, to: &str) {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;

    let mut socket = std::os::unix::net::UnixStream::connect_addr(&socket_of(bus)).unwrap();
    let me = std::fs::metadata("/proc/self").unwrap().uid().to_string();
    let me: String = me.bytes().map(|b| format!("{b:02x}")).collect();
    write!(socket, "\0AUTH EXTERNAL {me}\r\n").unwrap();
    let mut said = String::new();
    let mut from = BufReader::new(socket.try_clone().unwrap());
    from.read_line(&mut said).unwrap();
    assert!(said.starts_with("OK"), "{said}");
    write!(socket, "BEGIN\r\n").unwrap();
    let hello = Message::method_call("/org/freedesktop/DBus", "Hello")
        .and_then(|m| m.destination("org.freedesktop.DBus"))
        .and_then(|m| m.build(&()))
        .unwrap();
    socket.write_all(hello.data()).unwrap();
    let odd = Message::method_call(item::PATH, "ContextMenu")
        .and_then(|m| m.destination(to))
        .and_then(|m| m.build(&(0i32, 0i32)))
        .unwrap();
    let mut odd = odd.data().to_vec();
    odd[2] |= 0x80;
    socket.write_all(&odd).unwrap();
    // The bus passes it on before it answers what came after it.
    std::thread::sleep(QUIET);
}

/// zbus before 5.19.2 stopped reading at such a message, and the tray was gone (RUSTSEC-2026-0724).
#[test]
fn a_message_nobody_knows_does_not_cut_the_tray_off() {
    let (bus, watcher, seen, desktop) = shown();
    send_what_nobody_knows(&bus, &desktop.item);
    assert!(!desktop.read().is_empty(), "the same item still answers");
    seen.hears_nothing();
    assert!(seen.tray.is_shown());
    assert!(watcher.items.try_recv().is_err(), "it did not come again");
}

/// A way to a bus that can be cut, as a bus cuts off a program.
struct Way {
    _dir: tempfile::TempDir,
    address: String,
    open: Receiver<std::os::unix::net::UnixStream>,
}

impl Way {
    fn to(bus: &Bus) -> Way {
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bus");
        let listener = UnixListener::bind(&path).unwrap();
        let at = socket_of(bus);
        let (tx, open) = channel();
        std::thread::spawn(move || {
            for ours in listener.incoming() {
                let ours = ours.unwrap();
                // No bus any more: the program sees its connection end.
                let Ok(theirs) = std::os::unix::net::UnixStream::connect_addr(&at) else {
                    continue;
                };
                let _ = tx.send(ours.try_clone().unwrap());
                pass(ours.try_clone().unwrap(), theirs.try_clone().unwrap());
                pass(theirs, ours);
            }
        });
        Way {
            address: format!("unix:path={}", path.display()),
            _dir: dir,
            open,
        }
    }

    /// Ends the connection that was made first of those still open.
    fn cut(&self) {
        let c = self.open.recv_timeout(SOON).unwrap();
        c.shutdown(std::net::Shutdown::Both).unwrap();
    }
}

/// Passes on what comes from `from`, and its end to both.
fn pass(mut from: std::os::unix::net::UnixStream, mut to: std::os::unix::net::UnixStream) {
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        for s in [from, to] {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
}

#[test]
fn a_tray_whose_connection_is_cut_comes_back_by_itself() {
    let bus = Bus::start();
    let watcher = Watcher::on(&bus, GOOD);
    let way = Way::to(&bus);
    let seen = tray_at(&way.address);
    seen.hears(TrayEvent::Shown);
    let first = watcher.items.recv_timeout(SOON).unwrap();
    way.cut();
    seen.hears(TrayEvent::Shown);
    let item = watcher.items.recv_timeout(SOON).unwrap();
    assert_ne!(item, first, "on a connection of its own");
    let desktop = Desktop {
        conn: bus.connect(),
        item,
    };
    assert!(!desktop.read().is_empty());
    // Without a bus there is no tray, and no more tries.
    drop(bus);
    seen.hears(TrayEvent::Gone);
}

#[test]
fn dropping_the_tray_leaves_the_bus() {
    let (_bus, _watcher, seen, desktop) = shown();
    drop(seen.tray);
    let there = || {
        block_on(desktop.conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &desktop.item,
        ))
        .unwrap()
        .body()
        .deserialize::<bool>()
        .unwrap()
    };
    let start = std::time::Instant::now();
    while there() {
        assert!(start.elapsed() < SOON, "still connected");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_desktop_reads_the_item_and_hears_what_changes() {
    let (_bus, _watcher, seen, d) = shown();
    let word = |n: &str| String::try_from(d.prop(item::PATH, item::FACE, n)).unwrap();
    assert_eq!(word("Id"), "doze");
    assert_eq!(word("Status"), "Active");
    let path = d.prop(item::PATH, item::FACE, "Menu");
    assert_eq!(path.value_signature().to_string(), "o");
    let signature = |n: &str| {
        d.prop(item::PATH, item::FACE, n)
            .value_signature()
            .to_string()
    };
    assert_eq!(signature("IconPixmap"), "a(iiay)");
    assert_eq!(signature("ToolTip"), "(sa(iiay)ss)");
    let calm = format!("{:?}", d.prop(item::PATH, item::FACE, "IconPixmap"));

    let signals = d.signals();
    seen.tray.set_icon(TrayIcon::Alert);
    assert_eq!(signals.recv_timeout(SOON).unwrap(), "NewIcon");
    let alert = format!("{:?}", d.prop(item::PATH, item::FACE, "IconPixmap"));
    assert_ne!(calm, alert);
    seen.tray.set_tooltip("doze · 4 awake");
    assert_eq!(signals.recv_timeout(SOON).unwrap(), "NewToolTip");
    let tip = format!("{:?}", d.prop(item::PATH, item::FACE, "ToolTip"));
    assert!(tip.contains("doze · 4 awake"), "{tip}");
    // The same again is no news.
    seen.tray.set_icon(TrayIcon::Alert);
    assert!(signals.recv_timeout(QUIET).is_err());

    d.call(item::PATH, item::FACE, "Activate", &(0i32, 0i32))
        .unwrap();
    seen.hears(TrayEvent::Clicked);
    let bad = d.call(item::PATH, item::FACE, "Explode", &());
    assert!(bad.is_err(), "an unknown call is refused, not left waiting");
}

#[test]
fn the_desktop_reads_the_menu_and_picks_from_it() {
    let (_bus, _watcher, seen, d) = shown();
    let lines = d.read();
    let words: Vec<&str> = lines.iter().map(|(_, w)| w.as_str()).collect();
    let want = [
        "Needs you (off)",
        "Open my__shop",
        "separator",
        "blog",
        "2 awake (off)",
        "Sleep",
    ];
    assert_eq!(words, want);
    d.event(lines[5].0, "clicked");
    assert_eq!(seen.picks.recv_timeout(SOON), Ok(0x1_0001));
    // A note is no command; hovering is no click.
    d.event(lines[4].0, "clicked");
    d.event(lines[5].0, "hovered");
    assert!(seen.picks.recv_timeout(QUIET).is_err());

    let group = d
        .menu(
            "GetGroupProperties",
            &(vec![lines[1].0, 77], Vec::<&str>::new()),
        )
        .unwrap();
    assert_eq!(
        group.header().signature().to_string(),
        "a(ia{sv})",
        "the group's shape"
    );
    let one = d.menu("GetProperty", &(lines[1].0, "label")).unwrap();
    let one = String::try_from(one.body().deserialize::<OwnedValue>().unwrap()).unwrap();
    assert_eq!(one, "Open my__shop");
    let events = vec![
        (lines[1].0, "clicked", Value::from(0i32), 0u32),
        (77, "clicked", Value::from(0i32), 0u32),
    ];
    let unknown = d.menu("EventGroup", &events).unwrap();
    assert_eq!(unknown.body().deserialize::<Vec<i32>>().unwrap(), [77]);
    assert_eq!(seen.picks.recv_timeout(SOON), Ok(0x1_0000));
    let bad = d.menu("GetLayout", &(77i32, -1i32, Vec::<&str>::new()));
    assert!(bad.is_err(), "a line that is not there");
}

#[test]
fn an_open_menu_stays_as_it_is_until_it_closes() {
    let (_bus, _watcher, seen, d) = shown();
    let signals = d.signals();
    let old = d.read();
    d.event(0, "opened");
    seen.tray.set_menu(&[MenuEntry::item(9, "Quit", "q")]);
    assert!(signals.recv_timeout(QUIET).is_err(), "told while open");
    assert_eq!(d.read(), old);
    d.event(0, "closed");
    assert_eq!(signals.recv_timeout(SOON).unwrap(), "LayoutUpdated");
    let new = d.read();
    assert_eq!(new[0].1, "Quit");
    assert_ne!(new[0].0, old[0].0, "its numbers are its own");
    // The click that was on its way is still the line that was clicked.
    d.event(old[5].0, "clicked");
    assert_eq!(seen.picks.recv_timeout(SOON), Ok(0x1_0001));
}

/// Xfce says that the menu is about to show, and never that it opened or closed.
#[test]
fn a_menu_only_said_to_be_about_to_show_is_left_alone_until_a_line_is_chosen() {
    let (_bus, _watcher, seen, d) = shown();
    let signals = d.signals();
    let old = d.read();
    d.menu("AboutToShowGroup", &vec![0]).unwrap();
    seen.tray.set_menu(&[MenuEntry::item(9, "Quit", "q")]);
    assert!(signals.recv_timeout(QUIET).is_err(), "told while open");
    assert_eq!(d.read(), old);
    d.event(old[5].0, "clicked");
    assert_eq!(seen.picks.recv_timeout(SOON), Ok(0x1_0001));
    assert_eq!(signals.recv_timeout(SOON).unwrap(), "LayoutUpdated");
    assert_eq!(d.read()[0].1, "Quit");
}

#[test]
fn a_menu_never_said_closed_is_fresh_when_opened_again() {
    let now = Instant::now();
    let quit = [MenuEntry::item(9, "Quit", "")];
    let mut m = Menu::new(&menu());
    m.event(0, "opened", now);
    m.set(&quit, now);
    assert_eq!(m.revision(), 1);
    assert_eq!(m.deadline(), None, "it will be said to close");
    assert!(m.about_to_show(0, now), "out of date");
    assert_eq!(m.revision(), 2);
    assert!(!m.about_to_show(0, now), "and now it is not");
    m.set(&menu(), now);
    m.event(0, "opened", now);
    assert_eq!(m.revision(), 3);
    m.set(&[], now);
    m.event(m.numbers()[4], "closed", now);
    assert_eq!(m.revision(), 3, "a submenu closing is not the menu's");
}

#[test]
fn a_menu_of_which_nothing_more_is_heard_is_let_go_after_a_minute() {
    let (t0, s) = (Instant::now(), Duration::from_secs);
    let mut m = Menu::new(&menu());
    m.about_to_show(0, t0);
    assert_eq!(m.deadline(), None, "nothing waits");
    m.set(&[], t0 + s(1));
    assert_eq!(m.deadline(), Some(t0 + s(60)));
    m.event(m.numbers()[4], "opened", t0 + s(30));
    m.let_go(t0 + s(60));
    assert_eq!(m.revision(), 1, "a submenu opened meanwhile");
    assert_eq!(m.deadline(), Some(t0 + s(90)));
    m.let_go(t0 + s(90));
    assert_eq!((m.revision(), m.deadline()), (2, None));
    m.set(&menu(), t0 + s(91));
    assert_eq!(m.revision(), 3, "closed: told at once");
}

#[test]
fn a_number_belongs_to_one_menu_and_old_ones_are_forgotten() {
    let now = Instant::now();
    let mut m = Menu::new(&menu());
    let sleep = m.numbers()[6];
    assert_eq!(m.pick(sleep), Some(0x1_0001));
    for _ in 0..8 {
        m.set(&[MenuEntry::item(9, "Quit", "")], now);
        assert_eq!(m.pick(sleep), Some(0x1_0001));
    }
    m.set(&[], now);
    assert_eq!(m.pick(sleep), None);
    for _ in 0..70_000 {
        m.set(&[MenuEntry::item(9, "Quit", "")], now);
        assert!(m.numbers()[1] > 0);
    }
}

#[test]
fn a_script_finds_a_command_by_its_words() {
    let m = Menu::new(&menu());
    assert_eq!(m.find(&["blog", "Sleep"]).unwrap().0, 0x1_0001);
    assert_eq!(m.find(&["my_shop"]).unwrap().0, 0x1_0000);
    assert!(m.find(&["blog", "2 awake"]).is_err());
    assert!(m.find(&["nothing"]).is_err());
    assert_eq!(
        m.text(),
        "[Needs you]\nOpen my_shop 10000\n----\nblog >\n  2 awake (disabled)\n  Sleep 10001\n"
    );
}

/// GNOME's lock, as far as the tray asks about it.
struct Lock(Connection);

impl Lock {
    fn on(bus: &Bus) -> Lock {
        let conn = bus.connect();
        let mut calls = MessageStream::from(&conn);
        let c = conn.clone();
        std::thread::spawn(move || {
            block_on(async {
                while let Some(Ok(m)) = calls.next().await {
                    if m.message_type() == Type::MethodCall {
                        c.reply(&m.header(), &true).await.unwrap();
                    }
                }
            });
        });
        block_on(conn.request_name("org.gnome.ScreenSaver")).unwrap();
        Lock(conn)
    }

    fn opens(&self) {
        let face = "org.gnome.ScreenSaver";
        let path = "/org/gnome/ScreenSaver";
        block_on(
            self.0
                .emit_signal(None::<&str>, path, face, "ActiveChanged", &false),
        )
        .unwrap();
    }
}

#[test]
fn a_tray_put_away_by_the_lock_is_not_gone() {
    let (bus, watcher, seen, _) = shown();
    let lock = Lock::on(&bus);
    let _c = watcher.leave();
    assert!(seen.events.recv_timeout(GRACE * 3).is_err(), "locked");
    lock.opens();
    let _back = Watcher::on(&bus, GOOD);
    seen.hears(TrayEvent::Shown);
}

#[test]
fn an_absence_is_told_once_after_the_grace_and_not_behind_a_lock() {
    let n = |i: u32| std::num::NonZeroU32::new(i).unwrap();
    let (t0, g) = (Instant::now(), Duration::from_secs(10));
    let mut a = Absence::new(g, t0);
    assert_eq!(a.deadline(), Some(t0 + g), "a start with no tray");
    a.shows(true, t0);
    assert_eq!(a.deadline(), None);
    a.shows(false, t0);
    a.due();
    assert_eq!(a.deadline(), None, "nothing is polled");
    a.asked(n(1));
    assert!(!a.answered(n(2), false), "another question's answer");
    assert!(!a.answered(n(1), true), "locked");
    a.lock(true, t0);
    assert_eq!(a.deadline(), None);
    a.lock(false, t0 + g);
    assert_eq!(a.deadline(), Some(t0 + g * 2));
    a.due();
    a.asked(n(3));
    assert!(a.answered(n(3), false));
    assert!(!a.answered(n(3), false), "once");
    a.lock(false, t0);
    assert_eq!(a.deadline(), None, "told: an unlock is nothing new");
    // It came back while the question was out.
    a.shows(false, t0);
    a.due();
    a.asked(n(4));
    a.shows(true, t0);
    assert!(!a.answered(n(4), false));
}

/// Every answer in every state the watcher's conversation can be in.
#[test]
fn what_the_watcher_says_decides_whether_the_item_shows() {
    let n = |i: u32| std::num::NonZeroU32::new(i).unwrap();
    let mut w = Watch::default();
    assert!(!w.shows() && !w.heeds());
    assert_eq!(w.hosts_changed(), Ask::Nothing, "no watcher has the item");
    assert_eq!(w.owner(true), Ask::Register);
    w.asked(Ask::Register, n(1));
    assert!(w.heeds() && !w.shows());
    assert_eq!(w.answered(n(9), Ok(None)), Ask::Nothing, "not ours");
    assert_eq!(w.answered(n(1), Ok(None)), Ask::Host);
    assert!(!w.shows(), "accepted; is anything drawn?");
    w.asked(Ask::Host, n(2));
    assert_eq!(w.answered(n(2), Ok(Some(true))), Ask::Nothing);
    assert!(w.shows());
    assert_eq!(w.hosts_changed(), Ask::Host);
    assert!(w.shows(), "until it says otherwise");
    w.asked(Ask::Host, n(3));
    w.answered(n(3), Ok(Some(false)));
    assert!(!w.shows());
    w.asked(Ask::Host, n(4));
    assert_eq!(w.owner(false), Ask::Nothing);
    w.answered(n(4), Ok(Some(true)));
    assert!(!w.shows(), "the answer of a watcher that has left");
    assert_eq!(w.owner(true), Ask::Register);
    w.asked(Ask::Register, n(5));
    assert_eq!(w.answered(n(5), Err(())), Ask::Nothing);
    assert!(!w.shows() && !w.heeds());
}

#[test]
fn an_icon_is_a_square_of_amber_with_the_pictures_shape() {
    let p = picture::Pictures::load(&icons()).unwrap();
    let [one, two] = p.of(TrayIcon::Calm) else {
        panic!()
    };
    assert_eq!((one.side, two.side), (22, 44));
    assert_eq!(one.argb.len(), 22 * 22 * 4);
    let at = |x: usize, y: usize| &one.argb[(y * 22 + x) * 4..][..4];
    assert_eq!(at(0, 0)[0], 0, "the margin is clear");
    assert_eq!(at(4, 1)[0], 0, "the picture's own clear pixel");
    assert_eq!(at(5, 1), [255, 0xF0, 0xA2, 0x4B]);
    assert_eq!(at(16, 20)[0], 255);
    assert_eq!(at(17, 20)[0], 0);
    let bad = Icons {
        calm: Icon {
            x1: b"no",
            x2: b"no",
        },
        ..icons()
    };
    assert!(picture::Pictures::load(&bad).is_err());
}
