//! Stands in for doze's daemon for shared containers in the tests of a project's side: it speaks the `share.` ops over a
//! real socket, does as the test says, and notes what it was asked.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use doze_control::{
    Frame, Hello, InstanceView, Op, Request, Response, ShareAsk, ShareDiffers, ShareProject,
    ShareView, codec, fault,
};
use doze_os::local_async::{Listener, ReadHalf, WriteHalf};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::task::JoinSet;

pub(super) const NAME: &str = "postgres-18";

/// What it has, and what it was asked.
#[derive(Debug, Default)]
pub(super) struct State {
    pub address: String,
    /// It knows of second names.
    pub second: bool,
    pub data: String,
    /// No connection goes through, and `share.ready` waits, until the project was quiet for the data.
    pub shut: bool,
    /// Who asked last.
    pub project: ShareProject,
    /// The settings are another project's.
    pub differs: bool,
    /// The project is not on the record.
    pub forgot: bool,
    /// How long until a stream that is asked for begins, and how many have.
    pub streams_in: Duration,
    pub streams: usize,
    /// How long a `share.join` takes.
    pub joins_in: Duration,
    /// The container's image is on its way, and this far.
    pub pulling: Option<doze_control::PullingView>,
    /// Why it may still be setting itself up, though it is awake.
    pub at_work: String,
    /// The container runs, and is not ready in its time.
    pub late: bool,
    /// Why the container cannot be had.
    pub refuses: String,
    /// That is so of this one alone.
    pub only: Option<String>,
    /// Those that are where they were and do not get ready, by their names: the kind of the refusal, and why.
    pub unready: BTreeMap<String, (&'static str, String)>,
    /// Which were to be ready, in order.
    pub readied: Vec<String>,
    /// The questions, `settings` said when they came with it.
    pub asked: Vec<String>,
    /// Where the last one that asked with settings said it was told the container is.
    pub was: String,
    pub quiet: Vec<String>,
    pub kept: Vec<Vec<String>>,
    /// Alive when the project said that it is quiet.
    pub watched: Option<u32>,
    pub alive_at_quiet: bool,
    /// The doze it says it is.
    pub build: Option<doze_control::Build>,
    /// Who asked it to end, by version. It hears only one that is digits alone, as the dozes before the betas do.
    pub told_to_end: Vec<String>,
}

/// One that serves until it is dropped.
pub(super) struct StandIn {
    pub state: Arc<Mutex<State>>,
    serving: tokio::task::JoinHandle<()>,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl StandIn {
    pub(super) fn at(socket: &Path) -> StandIn {
        StandIn::with(
            socket,
            Arc::new(Mutex::new(State {
                address: "127.0.0.1:5432".into(),
                data: "one".into(),
                ..State::default()
            })),
        )
    }

    /// The next one, with what the one before had.
    pub(super) fn with(socket: &Path, state: Arc<Mutex<State>>) -> StandIn {
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let listener = Listener::bind(socket).unwrap();
        let shared = state.clone();
        let serving = doze_os::task::spawn(async move {
            let mut conns = JoinSet::new();
            while let Ok((from, to)) = listener.accept().await {
                conns.spawn(serve(shared.clone(), from, to));
            }
        });
        StandIn { state, serving }
    }

    pub(super) fn now(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The container starts empty: the door is shut until the project is quiet.
    pub(super) fn renew(&self, data: &str) {
        let mut s = self.now();
        (s.data, s.shut) = (data.into(), true);
    }

    /// Waits until it was told `n` times that the project is quiet.
    pub(super) async fn quiet(&self, n: usize) {
        for _ in 0..400 {
            if self.now().quiet.len() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("it was not told: {:?}", self.now());
    }
}

async fn serve(state: Arc<Mutex<State>>, mut from: ReadHalf, mut to: WriteHalf) {
    let hello = Frame {
        hello: Some(Hello {
            proto: 2,
            doze: state.lock().unwrap().build.clone(),
            ..Hello::default()
        }),
        ..Frame::default()
    };
    if send(&mut to, &hello).await.is_none() {
        return;
    }
    let mut lines = codec::Decoder::new();
    let mut buf = vec![0u8; 4096];
    while let Ok(n @ 1..) = from.read(&mut buf).await {
        lines.push(&buf[..n]);
        while let Some(line) = lines.next_line().unwrap() {
            // The first line is the client's hello.
            let Ok(req) = serde_json::from_slice::<Request>(line) else {
                continue;
            };
            let Some(op) = Op::parse(&req.op) else {
                continue;
            };
            if op == Op::Subscribe {
                return stream(&state, &mut to, req.id).await;
            }
            let response = match op {
                Op::ShareStop => told_to_end(&state, req.build),
                _ => answer(&state, op, req.share.unwrap_or_default()).await,
            };
            let frame = Frame {
                id: req.id,
                response: Some(response),
                ..Frame::default()
            };
            if send(&mut to, &frame).await.is_none() {
                return;
            }
        }
    }
}

async fn send(to: &mut WriteHalf, frame: &Frame) -> Option<()> {
    to.write_all(&codec::encode(frame).unwrap()).await.ok()
}

/// The instances, and again each time they are others.
async fn stream(state: &Mutex<State>, to: &mut WriteHalf, id: u64) {
    let wait = state.lock().unwrap().streams_in;
    tokio::time::sleep(wait).await;
    state.lock().unwrap().streams += 1;
    let mut last = None;
    loop {
        let now = view(&state.lock().unwrap());
        if last.as_ref() != Some(&now) {
            let frame = Frame {
                id,
                topic: "instances".into(),
                instances: vec![now.clone()],
                ..Frame::default()
            };
            if send(to, &frame).await.is_none() {
                return;
            }
            last = Some(now);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(super) fn view(s: &State) -> InstanceView {
    InstanceView {
        name: NAME.into(),
        data: s.data.clone(),
        waits_for: match s.shut {
            true => vec![s.project.clone()],
            false => Vec::new(),
        },
        pulling: s.pulling.clone(),
        ..InstanceView::default()
    }
}

/// As long as it is told to, and as the door is shut.
async fn takes_its_time(state: &Mutex<State>, op: Op) {
    if op == Op::ShareJoin {
        let takes = state.lock().unwrap().joins_in;
        tokio::time::sleep(takes).await;
    }
    while op == Op::ShareReady && state.lock().unwrap().shut {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn blog_differs() -> ShareDiffers {
    ShareDiffers {
        projects: vec![ShareProject {
            name: "blog".into(),
            dir: "/code/blog".into(),
        }],
        settings: vec!["TZ".into()],
        unseen: Vec::new(),
    }
}

/// Notes what is asked.
fn note(state: &Mutex<State>, op: Op, ask: &ShareAsk, settings: &str) {
    let check = if ask.check { " check" } else { "" };
    let mut s = state.lock().unwrap();
    s.asked.push(format!("{}{settings}{check}", op.as_str()));
    if op == Op::ShareReady {
        s.readied.push(ask.name.clone());
    }
    if !settings.is_empty() {
        s.was.clone_from(&ask.was);
    }
    // Written as the real one writes it: a link to a folder is that folder.
    s.project = crate::share::project::who(&ask.project).unwrap();
}

/// Where the container is.
fn reached(s: &State) -> Response {
    Response {
        ok: true,
        share: Some(ShareView {
            address: s.address.clone(),
            second: s.second,
            data: s.data.clone(),
            at_work: s.at_work.clone(),
            ..ShareView::default()
        }),
        ..Response::default()
    }
}

/// An old doze that nobody uses is asked to end.
fn told_to_end(state: &Mutex<State>, asks: Option<doze_control::Build>) -> Response {
    let version = asks.unwrap_or_default().version;
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ok = version.split('.').all(number);
    state.lock().unwrap().told_to_end.push(version);
    Response {
        ok,
        code: (if ok { "" } else { fault::NOT_NEWER }).into(),
        ..Response::default()
    }
}

async fn answer(state: &Mutex<State>, op: Op, ask: ShareAsk) -> Response {
    if op == Op::Status {
        return Response {
            ok: true,
            instances: vec![view(&state.lock().unwrap())],
            ..Response::default()
        };
    }
    let settings = if ask.settings.is_null() {
        ""
    } else {
        " settings"
    };
    note(state, op, &ask, settings);
    takes_its_time(state, op).await;
    let mut s = state.lock().unwrap();
    let refused = |code: &str, error: String| Response {
        error,
        code: code.into(),
        ..Response::default()
    };
    match op {
        Op::ShareKeep => s.kept.push(ask.names),
        Op::ShareQuiet => {
            s.alive_at_quiet |= s.watched.is_some_and(doze_os::process::alive);
            if ask.data == s.data {
                s.shut = false;
            }
            s.quiet.push(ask.data);
        }
        Op::ShareReady if s.late => {
            return refused(fault::STARTING, "postgres-18 is not ready yet".into());
        }
        Op::ShareReady if s.unready.contains_key(&ask.name) => {
            let (code, why) = s.unready[&ask.name].clone();
            return refused(code, why);
        }
        _ if !s.refuses.is_empty() && s.only.as_ref().is_none_or(|n| *n == ask.name) => {
            return refused("", s.refuses.clone());
        }
        _ if s.forgot && settings.is_empty() => {
            return refused(fault::NOT_A_USER, "shop does not use postgres-18".into());
        }
        _ if s.differs && !settings.is_empty() => {
            return Response {
                share: Some(ShareView {
                    differs: Some(blog_differs()),
                    ..ShareView::default()
                }),
                ..refused(fault::DIFFERS, "blog uses it with other settings".into())
            };
        }
        _ => {
            s.forgot = false;
            return reached(&s);
        }
    }
    Response {
        ok: true,
        ..Response::default()
    }
}
