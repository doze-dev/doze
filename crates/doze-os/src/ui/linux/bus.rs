//! The item's thread: one loop over what comes from the bus and what the app changed.

use std::num::NonZeroU32;
use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::{Duration, Instant};

use async_channel::Receiver;
use futures_lite::{StreamExt as _, future};
use zbus::address::Transport;
use zbus::address::transport::UnixSocket;
use zbus::connection::Builder;
use zbus::message::{Flags, Header, Message, Type};
use zbus::zvariant::{StructureBuilder, Value};
use zbus::{Address, Connection, MessageStream};

use super::super::{TrayEvent, TrayIcon};
use super::absence::Absence;
use super::item::{self, FACE, MENU, MENU_PATH, PATH};
use super::watch::{Ask, Watch};
use super::{Place, Shared};

const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const LOCK: &str = "org.gnome.ScreenSaver";
const LOCK_PATH: &str = "/org/gnome/ScreenSaver";

/// The signals the item follows. Everything else on the bus stays there: a rule the bus applies costs no wake here.
const RULES: [&str; 4] = [
    "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.kde.StatusNotifierWatcher'",
    "type='signal',interface='org.kde.StatusNotifierWatcher',member='StatusNotifierHostRegistered'",
    "type='signal',interface='org.kde.StatusNotifierWatcher',member='StatusNotifierHostUnregistered'",
    "type='signal',interface='org.gnome.ScreenSaver',member='ActiveChanged'",
];

/// What the desktop was last told, so it hears of a change once.
#[derive(PartialEq, Eq, Clone)]
struct Told {
    icon: TrayIcon,
    tooltip: String,
    revision: u32,
}

impl Told {
    fn now(s: &Shared) -> Told {
        let f = s.face();
        Told {
            icon: f.icon,
            tooltip: f.tooltip.clone(),
            revision: f.menu.revision(),
        }
    }
}

/// Why the loop turned.
enum Woke {
    Message(Option<zbus::Result<Message>>),
    /// The app changed the face.
    Changed,
    /// The app dropped the item.
    Dropped,
    /// The tray has been missing for the grace, or a menu has waited long enough.
    Due,
}

struct Bus<'a> {
    conn: Connection,
    shared: &'a Shared,
    watch: Watch,
    absence: Absence,
    told: Told,
}

/// The way to the bus. A socket is connected here, on the item's own thread: zbus would do it on the `blocking` crate's
/// pool, whose thread then wakes twice a second for as long as the app runs.
fn connect(address: Address) -> zbus::Result<Builder<'static>> {
    let socket = match address.transport() {
        Transport::Unix(unix) => match unix.path() {
            UnixSocket::File(path) => SocketAddr::from_pathname(path)?,
            UnixSocket::Abstract(name) => SocketAddr::from_abstract_name(name.as_bytes())?,
            _ => return Builder::address(address),
        },
        _ => return Builder::address(address),
    };
    let stream = UnixStream::connect_addr(&socket)?;
    Ok(Builder::async_io_unix_stream(stream))
}

/// How long to wait before the bus is tried again: twice as long each time, up to the most, and as at first after a
/// connection that lasted.
const AGAIN: Duration = Duration::from_secs(1);
const AGAIN_AT_MOST: Duration = Duration::from_mins(1);

/// Serves the item on the bus at `address` (the session's, for `None`) until the app drops it or there is no bus.
///
/// A connection that is cut is made again: the bus may be started anew, and zbus before 5.19.2 stopped reading at a message
/// it did not know (RUSTSEC-2026-0724).
pub(super) async fn run(
    address: Option<String>,
    grace: Duration,
    shared: &Shared,
    changes: &Receiver<()>,
) -> zbus::Result<()> {
    let mut wait = AGAIN;
    loop {
        let address = match &address {
            Some(a) => a.parse()?,
            None => Address::session()?,
        };
        let began = Instant::now();
        match once(address, grace, shared, changes).await? {
            Ended::Dropped => return Ok(()),
            Ended::Cut(why) => {
                eprintln!("doze: the tray's connection was cut ({why}); trying again")
            }
        }
        shared.moved(Place::Between);
        if began.elapsed() > AGAIN_AT_MOST {
            wait = AGAIN;
        }
        if dropped_within(wait, changes).await {
            return Ok(());
        }
        wait = (wait * 2).min(AGAIN_AT_MOST);
    }
}

/// Waits for `time`; whether the app dropped the item meanwhile. What changed is read when there is a bus again.
async fn dropped_within(time: Duration, changes: &Receiver<()>) -> bool {
    let dropped = async {
        while changes.recv().await.is_ok() {}
        true
    };
    let over = async {
        async_io::Timer::after(time).await;
        false
    };
    future::or(dropped, over).await
}

/// How a connection ended.
enum Ended {
    /// The app dropped the item.
    Dropped,
    Cut(String),
}

/// Serves the item over one connection. An error is one from before there was any.
async fn once(
    address: Address,
    grace: Duration,
    shared: &Shared,
    changes: &Receiver<()>,
) -> zbus::Result<Ended> {
    let to = connect(address)?;
    // zbus's executor runs here, beside the loop, rather than on a thread of its own.
    let conn = to.internal_executor(false).build().await?;
    let zbus = conn.clone();
    let ticks = async {
        loop {
            zbus.executor().tick().await;
        }
    };
    let bus = Bus {
        told: Told::now(shared),
        conn,
        shared,
        watch: Watch::default(),
        absence: Absence::new(grace, Instant::now()),
    };
    let ended = future::or(bus.serve(changes), ticks).await;
    Ok(ended.unwrap_or_else(|e| Ended::Cut(e.to_string())))
}

impl Bus<'_> {
    async fn serve(mut self, changes: &Receiver<()>) -> zbus::Result<Ended> {
        let mut messages = MessageStream::from(&self.conn);
        for rule in RULES {
            let msg = Message::method_call(DBUS_PATH, "AddMatch")?
                .destination(DBUS)?
                .interface(DBUS)?
                .with_flags(Flags::NoReplyExpected)?
                .build(&rule)?;
            self.conn.send(&msg).await?;
        }
        // Asked whether or not a watcher is there: with none, the bus itself says no.
        self.ask(Ask::Register).await?;
        loop {
            let menu = self.shared.face().menu.deadline();
            let deadline = self.absence.deadline().into_iter().chain(menu).min();
            let message = async { Woke::Message(messages.next().await) };
            let change = async {
                changes
                    .recv()
                    .await
                    .map_or(Woke::Dropped, |()| Woke::Changed)
            };
            let due = async {
                match deadline {
                    Some(t) => async_io::Timer::at(t).await,
                    None => future::pending().await,
                };
                Woke::Due
            };
            let woke = future::or(message, future::or(change, due)).await;
            match woke {
                Woke::Dropped => return Ok(Ended::Dropped),
                Woke::Message(None) => return Ok(Ended::Cut("nothing more comes".to_owned())),
                Woke::Changed => {}
                Woke::Due => {
                    let now = Instant::now();
                    self.shared.face().menu.let_go(now);
                    if self.absence.deadline().is_some_and(|t| t <= now) {
                        self.ask_lock().await?;
                    }
                }
                Woke::Message(Some(m)) => self.heard(&m?).await?,
            }
            self.say().await?;
        }
    }

    async fn ask(&mut self, ask: Ask) -> zbus::Result<()> {
        let call = |interface: &'static str, member: &'static str| {
            Message::method_call(WATCHER_PATH, member)?
                .destination(WATCHER)?
                .interface(interface)?
                .with_flags(Flags::NoAutoStart)
        };
        let msg = match ask {
            Ask::Nothing => return Ok(()),
            Ask::Register => {
                let me = self.conn.unique_name().map_or("", |n| n.as_str());
                call(WATCHER, "RegisterStatusNotifierItem")?.build(&me)?
            }
            Ask::Host => {
                call(PROPERTIES, "Get")?.build(&(WATCHER, "IsStatusNotifierHostRegistered"))?
            }
        };
        // Its answer comes through the loop: a watcher may ask the item about itself before it answers.
        self.watch.asked(ask, msg.primary_header().serial_num());
        self.conn.send(&msg).await
    }

    /// Asks GNOME whether the screen is locked; any other desktop answers that it knows no such thing.
    async fn ask_lock(&mut self) -> zbus::Result<()> {
        self.absence.due();
        let msg = Message::method_call(LOCK_PATH, "GetActive")?
            .destination(LOCK)?
            .interface(LOCK)?
            .with_flags(Flags::NoAutoStart)?
            .build(&())?;
        self.absence.asked(msg.primary_header().serial_num());
        self.conn.send(&msg).await
    }

    async fn heard(&mut self, m: &Message) -> zbus::Result<()> {
        let header = m.header();
        let ask = match m.message_type() {
            Type::MethodCall => return self.answer(m, &header).await,
            Type::MethodReturn => {
                let body = m.body();
                // The lock's answer is a plain yes or no, the watcher's a property's value.
                let plain = body.deserialize::<bool>().ok();
                let value = || bool::try_from(body.deserialize::<Value<'_>>().ok()?).ok();
                self.answered(&header, Ok(plain.or_else(value)))
            }
            Type::Error => self.answered(&header, Err(())),
            Type::Signal => match header.member().map(|n| n.as_str()) {
                Some("NameOwnerChanged") => match m.body().deserialize::<(&str, &str, &str)>() {
                    Ok((WATCHER, _, owner)) => self.watch.owner(!owner.is_empty()),
                    _ => Ask::Nothing,
                },
                Some("ActiveChanged") => {
                    if let Ok(locked) = m.body().deserialize::<bool>() {
                        self.absence.lock(locked, Instant::now());
                    }
                    Ask::Nothing
                }
                Some("StatusNotifierHostRegistered" | "StatusNotifierHostUnregistered") => {
                    self.watch.hosts_changed()
                }
                _ => Ask::Nothing,
            },
        };
        let shows = self.watch.shows();
        let place = self.shared.face().place;
        if shows != (place == Place::Shown) {
            self.absence.shows(shows, Instant::now());
            self.shared
                .moved(if shows { Place::Shown } else { Place::Between });
        }
        self.ask(ask).await
    }

    fn answered(&mut self, header: &Header<'_>, said: Result<Option<bool>, ()>) -> Ask {
        let Some(serial): Option<NonZeroU32> = header.reply_serial() else {
            return Ask::Nothing;
        };
        if self.absence.answered(serial, said == Ok(Some(true))) {
            self.shared.moved(Place::Nowhere);
        }
        self.watch.answered(serial, said)
    }

    /// Says what changed since the desktop was last told, while there is a tray to tell.
    async fn say(&mut self) -> zbus::Result<()> {
        let now = Told::now(self.shared);
        if now == self.told {
            return Ok(());
        }
        let was = std::mem::replace(&mut self.told, now);
        if !self.watch.heeds() {
            return Ok(());
        }
        let c = &self.conn;
        let to = None::<&str>;
        if was.icon != self.told.icon {
            c.emit_signal(to, PATH, FACE, "NewIcon", &()).await?;
        }
        if was.tooltip != self.told.tooltip {
            c.emit_signal(to, PATH, FACE, "NewToolTip", &()).await?;
        }
        if was.revision != self.told.revision {
            let body = (self.told.revision, 0i32);
            c.emit_signal(to, MENU_PATH, MENU, "LayoutUpdated", &body)
                .await?;
        }
        Ok(())
    }

    async fn answer(&self, m: &Message, h: &Header<'_>) -> zbus::Result<()> {
        let path = h.path().map_or("", |p| p.as_str());
        let interface = h.interface().map_or("", |i| i.as_str());
        let member = h.member().map_or("", |n| n.as_str());
        let reply = match (path, interface) {
            (PATH | MENU_PATH, "org.freedesktop.DBus.Introspectable") => {
                let xml = if path == PATH {
                    item::ITEM_XML
                } else {
                    item::MENU_XML
                };
                Message::method_return(h)?.build(&xml).ok()
            }
            (_, "org.freedesktop.DBus.Peer") if member == "Ping" => {
                Message::method_return(h)?.build(&()).ok()
            }
            (PATH | MENU_PATH, PROPERTIES) => self.properties(m, h, path == PATH, member),
            (PATH, FACE | "") => self.item(h, member),
            (MENU_PATH, MENU | "") => self.menu(m, h, member),
            _ => None,
        };
        let reply = match reply {
            Some(r) => r,
            None => Message::error(h, "org.freedesktop.DBus.Error.InvalidArgs")?.build(
                &format!("doze's tray has no {interface}.{member} for this at {path}"),
            )?,
        };
        if h.primary().flags().contains(Flags::NoReplyExpected) {
            return Ok(());
        }
        // A caller that has gone is no reason to stop.
        self.conn.send(&reply).await
    }

    fn properties(&self, m: &Message, h: &Header<'_>, item: bool, member: &str) -> Option<Message> {
        let mut all = if item {
            item::props(self.shared)
        } else {
            item::menu_props()
        };
        let back = Message::method_return(h).ok()?;
        match member {
            "GetAll" => back.build(&all).ok(),
            "Get" => {
                let body = m.body();
                let (_, name) = body.deserialize::<(&str, &str)>().ok()?;
                back.build(&all.remove(name)?).ok()
            }
            _ => None,
        }
    }

    fn item(&self, h: &Header<'_>, member: &str) -> Option<Message> {
        match member {
            "Activate" | "SecondaryActivate" => self.shared.tell(TrayEvent::Clicked),
            "ContextMenu" | "Scroll" => {}
            _ => return None,
        }
        Message::method_return(h).ok()?.build(&()).ok()
    }

    fn menu(&self, m: &Message, h: &Header<'_>, member: &str) -> Option<Message> {
        let body = m.body();
        let back = Message::method_return(h).ok()?;
        match member {
            "GetLayout" => {
                let (id, depth, _) = body.deserialize::<(i32, i32, Vec<&str>)>().ok()?;
                let f = self.shared.face();
                let reply = StructureBuilder::new()
                    .add_field(f.menu.revision())
                    .append_field(f.menu.layout(id, depth)?.into())
                    .build()
                    .ok()?;
                back.build(&reply).ok()
            }
            "GetGroupProperties" => {
                let (mut ids, _) = body.deserialize::<(Vec<i32>, Vec<&str>)>().ok()?;
                let f = self.shared.face();
                if ids.is_empty() {
                    ids = f.menu.numbers();
                }
                let lines: Vec<_> = ids
                    .into_iter()
                    .filter_map(|i| Some((i, f.menu.props(i)?)))
                    .collect();
                back.build(&lines).ok()
            }
            "GetProperty" => {
                let (id, name) = body.deserialize::<(i32, &str)>().ok()?;
                back.build(&self.shared.face().menu.props(id)?.remove(name)?)
                    .ok()
            }
            "Event" => {
                let (id, what, _, _) = body.deserialize::<(i32, &str, Value<'_>, u32)>().ok()?;
                self.event(id, what);
                back.build(&()).ok()
            }
            "EventGroup" => {
                let events = body
                    .deserialize::<Vec<(i32, &str, Value<'_>, u32)>>()
                    .ok()?;
                let mut unknown = Vec::new();
                for (id, what, _, _) in events {
                    if !self.event(id, what) {
                        unknown.push(id);
                    }
                }
                back.build(&unknown).ok()
            }
            "AboutToShow" => {
                let id = body.deserialize::<i32>().ok()?;
                back.build(&self.shared.face().menu.about_to_show(id, Instant::now()))
                    .ok()
            }
            "AboutToShowGroup" => {
                let ids = body.deserialize::<Vec<i32>>().ok()?;
                let mut f = self.shared.face();
                let (known, unknown): (Vec<i32>, Vec<i32>) =
                    ids.into_iter().partition(|i| f.menu.knows(*i));
                let stale: Vec<i32> = known
                    .into_iter()
                    .filter(|i| f.menu.about_to_show(*i, Instant::now()))
                    .collect();
                back.build(&(stale, unknown)).ok()
            }
            _ => None,
        }
    }

    /// Something happened to the line `id`; whether it is one of ours.
    fn event(&self, id: i32, what: &str) -> bool {
        let (known, pick) = {
            let mut f = self.shared.face();
            let pick = (what == "clicked").then(|| f.menu.pick(id)).flatten();
            let known = f.menu.knows(id);
            f.menu.event(id, what, Instant::now());
            (known, pick)
        };
        // Said with the face let go: the app may answer a pick by setting the menu.
        if let Some(id) = pick {
            self.shared.picked(id);
        }
        known
    }
}
