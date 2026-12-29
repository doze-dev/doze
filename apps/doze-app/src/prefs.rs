//! The app's preferences: `$DOZE_HOME/desk/prefs.json`, the Go app's file and keys (Go `internal/desk/prefs`), so
//! moving between the two apps keeps the window's frame and the mode. A write changes only the keys this app owns
//! and keeps every other key as it was. Written atomically (a temporary file renamed over it).
//!
//! The file is read once, before the window's thread draws; from then on what it holds is kept here, and a change is
//! written by a thread of its own ([`Kept`]), so a disk that hangs holds up no click.
//!
//! Nothing is written until [`set_home`] names the home: a screenshot or a bench run has none.
#![allow(
    clippy::disallowed_methods,
    reason = "read before the window's thread draws, written by the thread of `Kept`"
)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use crate::theme::{Choice, Mode};

pub(crate) mod page;
pub(crate) mod recall;

static KEPT: OnceLock<Kept> = OnceLock::new();

/// The file as this run has it, and the thread that writes it.
struct Kept {
    path: PathBuf,
    now: Mutex<Map<String, Value>>,
    write: Mutex<mpsc::Sender<Write>>,
}

/// What the writing thread is asked.
enum Write {
    /// The file whole, as it is to be.
    All(Map<String, Value>),
    /// To say so once all before it is written.
    Tell(async_channel::Sender<()>),
}

impl Kept {
    fn at(path: PathBuf) -> Kept {
        let (write, asked) = mpsc::channel();
        let now = Mutex::new(load_at(&path));
        let file = path.clone();
        let _ = std::thread::Builder::new()
            .name("doze-app prefs".into())
            .spawn(move || write_all(&file, &asked));
        Kept {
            path,
            now,
            write: Mutex::new(write),
        }
    }

    fn load(&self) -> Map<String, Value> {
        let now = self.now.lock();
        now.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn save(&self, edit: impl FnOnce(&mut Map<String, Value>)) {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        let was = now.clone();
        edit(&mut now);
        // Sent before the next change is made, so the file ends as the last one left it.
        if *now != was {
            self.ask(Write::All(now.clone()));
        }
    }

    fn ask(&self, w: Write) {
        let write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = write.send(w);
    }

    /// Ends once what was changed until now is in the file.
    fn written(&self) -> impl Future<Output = ()> + use<> {
        let (tell, told) = async_channel::bounded(1);
        self.ask(Write::Tell(tell));
        async move {
            let _ = told.recv().await;
        }
    }
}

/// Writes what is asked for, the newest alone when several wait.
fn write_all(path: &Path, asked: &mpsc::Receiver<Write>) {
    while let Ok(first) = asked.recv() {
        let (mut all, mut tell) = (None, Vec::new());
        for w in std::iter::once(first).chain(asked.try_iter()) {
            match w {
                Write::All(m) => all = Some(m),
                Write::Tell(t) => tell.push(t),
            }
        }
        if let Some(m) = all {
            write_at(path, m);
        }
        for t in tell {
            let _ = t.try_send(());
        }
    }
}

/// The project the window last showed (Go's `lastDir`), written with the frame when the window closes.
static LAST_DIR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Notes the project the window shows, for `lastDir`.
pub(crate) fn note_dir(dir: &str) {
    if dir.is_empty() {
        return;
    }
    if let Ok(mut d) = LAST_DIR.lock() {
        *d = Some(dir.to_owned());
    }
}

/// Names the doze home whose prefs this run reads and writes, and reads them.
pub(crate) fn set_home(home: &Path) {
    let _ = KEPT.set(Kept::at(home.join("desk").join("prefs.json")));
}

/// Ends once every change is in the file: the app waits for it before it quits.
pub(crate) async fn written() {
    if let Some(k) = KEPT.get() {
        k.written().await;
    }
}

fn path() -> Option<PathBuf> {
    KEPT.get().map(|k| k.path.clone())
}

fn load() -> Map<String, Value> {
    KEPT.get().map(Kept::load).unwrap_or_default()
}

fn load_at(path: &Path) -> Map<String, Value> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default()
}

fn save(edit: impl FnOnce(&mut Map<String, Value>)) {
    if let Some(k) = KEPT.get() {
        k.save(edit);
    }
}

fn write_at(path: &Path, m: Map<String, Value>) {
    let Ok(mut text) = serde_json::to_string_pretty(&Value::Object(m)) else {
        return;
    };
    text.push('\n');
    if let Some(dir) = path.parent() {
        let _ = doze_os::fs::create_private(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The window's last frame (`window`: Go's `{X, Y, W, H}`), when it was placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) x: i64,
    pub(crate) y: i64,
    pub(crate) w: i64,
    pub(crate) h: i64,
}

fn frame_of(m: &Map<String, Value>) -> Option<Frame> {
    let f = m.get("window")?;
    let n = |k: &str| f.get(k).and_then(Value::as_i64).unwrap_or(0);
    let fr = Frame {
        x: n("X"),
        y: n("Y"),
        w: n("W"),
        h: n("H"),
    };
    (fr.w > 0 && fr.h > 0).then_some(fr)
}

/// The frame the window had when it last closed.
pub(crate) fn frame() -> Option<Frame> {
    frame_of(&load())
}

/// Keeps the frame, the project the window last showed (`lastDir`, when there was one) and the time the window
/// closed (`windowClosed`, for "while the window was closed"), as Go's `WindowClosing` does.
pub(crate) fn save_frame(f: Frame) {
    let dir = LAST_DIR.lock().ok().and_then(|d| d.clone());
    save(|m| {
        if let Some(d) = dir {
            m.insert("lastDir".into(), Value::String(d));
        }
        m.insert(
            "window".into(),
            json!({"X": f.x, "Y": f.y, "W": f.w, "H": f.h}),
        );
        let now: chrono_free::Rfc3339 = SystemTime::now().into();
        m.insert("windowClosed".into(), Value::String(now.0));
    });
}

/// The mode last chosen (`mode`).
pub(crate) fn theme() -> Choice {
    choice_of(&load())
}

/// The choice a prefs file holds. Its `theme` (a palette's name, from the Go app or an older doze) is not read:
/// every palette is the one look now, so an old name is no error and changes nothing.
fn choice_of(m: &Map<String, Value>) -> Choice {
    let mode = m.get("mode").and_then(Value::as_str).unwrap_or("");
    Choice {
        mode: Mode::parse(mode).unwrap_or_default(),
    }
}

/// Keeps the mode. The `theme` key is left as it is, for the Go app that still reads it.
pub(crate) fn save_theme(c: Choice) {
    save(|m| {
        let mode = match c.mode {
            Mode::System => "system",
            Mode::Dark => "dark",
            Mode::Light => "light",
        };
        m.insert("mode".into(), Value::String(mode.into()));
    });
}

/// The overview's view remembered for a stack (`views`, by the stack's key): `tiles`, `list`, `map`, `grid`.
pub(crate) fn view(key: &str) -> Option<String> {
    load()
        .get("views")
        .and_then(|v| v.get(key))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Keeps a stack's view.
pub(crate) fn save_view(key: &str, view: &str) {
    save(|m| {
        let views = m.entry("views").or_insert_with(|| json!({}));
        if let Some(o) = views.as_object_mut() {
            o.insert(key.into(), Value::String(view.into()));
        }
    });
}

/// The lists' row height (`density`; the Go app kept it in the page's local storage): `compact`, `cosy`, `roomy`.
pub(crate) fn density() -> String {
    load()
        .get("density")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

/// Keeps the density.
pub(crate) fn save_density(word: &str) {
    save(|m| {
        m.insert("density".into(), Value::String(word.into()));
    });
}

/// The getting-started strip was put away, and whether a connection was ever seen (`hints`).
pub(crate) fn hints() -> (bool, bool) {
    let m = load();
    let h = m.get("hints");
    let b = |k: &str| {
        h.and_then(|h| h.get(k))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    (b("dismissed"), b("connected"))
}

/// A once-only thing is due: this run has a home (a shot or a bench has none) and `hints.<key>` was never noted
/// (the adoption notice, the default-Docker question).
pub(crate) fn once_due(key: &str) -> bool {
    path().is_some()
        && !load()
            .get("hints")
            .and_then(|h| h.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

/// Puts the strip away for good (`hints.dismissed`), or notes the first connection seen (`hints.connected`).
pub(crate) fn save_hint(key: &str) {
    save(|m| {
        let hints = m.entry("hints").or_insert_with(|| json!({}));
        if let Some(o) = hints.as_object_mut() {
            o.insert(key.into(), Value::Bool(true));
        }
    });
}

/// RFC 3339 in UTC from a `SystemTime`, without a date crate (the civil-from-days algorithm).
mod chrono_free {
    use std::time::{SystemTime, UNIX_EPOCH};

    pub(crate) struct Rfc3339(pub String);

    impl From<SystemTime> for Rfc3339 {
        fn from(t: SystemTime) -> Self {
            let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let (days, rem) = (secs / 86_400, secs % 86_400);
            let (y, m, d) = civil(i64::try_from(days).unwrap_or(0));
            Rfc3339(format!(
                "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
                rem / 3600,
                rem % 3600 / 60,
                rem % 60
            ))
        }
    }

    /// Howard Hinnant's days-to-civil.
    fn civil(z: i64) -> (i64, i64, i64) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    #[cfg(test)]
    mod tests {
        use super::Rfc3339;
        use std::time::{Duration, UNIX_EPOCH};

        #[test]
        fn dates_are_civil() {
            let t = UNIX_EPOCH + Duration::from_secs(1_760_191_480);
            assert_eq!(Rfc3339::from(t).0, "2025-10-11T14:04:40Z");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kept, choice_of, frame_of, load_at, recall};
    use crate::theme::Mode;
    use doze_desk::favourites::Favourite;
    use serde_json::json;

    #[test]
    fn an_old_palette_name_reads_as_the_one_look() {
        for name in [
            "violet",
            "teal",
            "burgundy",
            "amber",
            "slate",
            "candidate-graphite",
            "nonsense",
            "",
        ] {
            let m = json!({"theme": name, "mode": "light"});
            assert_eq!(
                choice_of(m.as_object().unwrap()).mode,
                Mode::Light,
                "{name}"
            );
        }
        let m = json!({"theme": 7});
        assert_eq!(choice_of(m.as_object().unwrap()).mode, Mode::System);
    }

    #[test]
    fn favourites_are_kept_beside_the_rest_and_a_file_from_before_them_reads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desk").join("prefs.json");
        let kept = Kept::at(file.clone());
        assert!(recall::list_in::<Favourite>(&kept.load(), "favourites").is_empty());
        kept.save(|m| {
            m.insert("density".into(), json!("cosy"));
        });
        assert!(recall::list_in::<Favourite>(&kept.load(), "favourites").is_empty());
        let page = Favourite {
            key: "/state/market".into(),
            stack: "market".into(),
            service: "storefront".into(),
        };
        let list = vec![page];
        kept.save(|m| {
            m.insert("favourites".into(), serde_json::to_value(&list).unwrap());
        });
        // The file has it once the app that quits has waited for it.
        doze_wait(kept.written());
        let m = load_at(&file);
        assert_eq!(m, kept.load());
        assert_eq!(recall::list_in::<Favourite>(&m, "favourites"), list);
        assert_eq!(m.get("density"), Some(&json!("cosy")));
        // One that does not read is left out; the others stay.
        let odd = json!({"favourites": [7, {"key": "/state/shop"}]});
        assert_eq!(
            recall::list_in::<Favourite>(odd.as_object().unwrap(), "favourites").len(),
            1
        );
    }

    fn doze_wait(f: impl Future<Output = ()>) {
        let (mut f, start) = (std::pin::pin!(f), std::time::Instant::now());
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        while f.as_mut().poll(&mut cx).is_pending() {
            assert!(start.elapsed().as_secs() < 10, "never written");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn the_go_frame_reads_and_an_unplaced_one_does_not() {
        let m = json!({"window": {"X": 10, "Y": 20, "W": 900, "H": 600}, "lastDir": "/x"});
        let f = frame_of(m.as_object().unwrap()).unwrap();
        assert_eq!((f.x, f.y, f.w, f.h), (10, 20, 900, 600));
        let none = json!({"window": {"X": 0, "Y": 0, "W": 0, "H": 0}});
        assert!(frame_of(none.as_object().unwrap()).is_none());
    }
}
