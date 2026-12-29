//! How the container of an attached `run` ends, listened for before it starts: one that is removed as it ends says it to
//! nobody who asks after. A code that is not heard is an error, never 0.

use super::Run;
use super::carry::{self, Came, Next, Over, TICK, Tick};
use super::stream::CANNOT_RUN;
use super::verbs::find;
use super::wait::{self, LATE};
use crate::Signal;
use crate::place::{Conn, Place};
use doze_containers_client::control::ContainerPhase;
use doze_containers_client::docker::{Docker, Ended};
use doze_containers_view::problem::{Code, Problem};
use doze_containers_view::{Container, Line, container, engine, verbs};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long a container that has ended has to be gone, with `--rm`: its name is free then.
const GONE: Duration = Duration::from_secs(10);

/// What is heard of a container's end, on a thread of its own.
pub(super) struct Listening {
    code: Receiver<i32>,
    gone: Receiver<()>,
}

/// How long a program that ends by the keys that leave a session has to be seen ended.
const SETTLES: Duration = Duration::from_millis(300);

/// How a run ended.
pub(super) enum End {
    Code(i32),
    /// Left with ctrl-p ctrl-q: the container, which runs on.
    Detached(Box<Container>),
    /// Left by a second Ctrl-C while it was waited for.
    Left,
    /// This run was told to end.
    Told(Signal),
}

/// Listens for the end of the container `id`, from now on.
pub(super) fn listen(place: &Place, id: &str) -> Listening {
    let ((code, heard), (gone, went)) = (mpsc::channel(), mpsc::channel());
    // With nobody to listen to, nothing is heard: which is said once it matters.
    if let Ok(mut endings) = Docker::at(place.docker_socket()).endings(id) {
        std::thread::spawn(move || {
            while let Ok(Some(ended)) = endings.after() {
                match ended {
                    Ended::Exited(with) => {
                        let _ = code.send(with);
                    }
                    Ended::Removed => {
                        let _ = gone.send(());
                        return;
                    }
                }
            }
        });
    }
    Listening {
        code: heard,
        gone: went,
    }
}

/// What goes on while the end is waited for: what asks this run to end, and what is done for the container then, the same
/// as while its output was carried.
pub(super) struct Meanwhile<'a> {
    pub came: &'a Came,
    pub tick: &'a mut dyn FnMut(Tick) -> Next,
}

/// The end of `made`, whose output is over. That may be long before: a program that writes to a file of its own has closed
/// what it was given. `detached`: the keys that leave it running were typed.
pub(super) fn of(
    x: &mut Run<'_, '_>,
    place: &Place,
    (made, rm, detached): (&Container, bool, bool),
    ends: &Listening,
    mut now: Meanwhile<'_>,
) -> Result<End, Problem> {
    let end = match detached
        .then(|| settled(x, place, made, &ends.code))
        .flatten()
    {
        Some(end) => end,
        None => code(x, place, made, &ends.code, &mut now)?,
    };
    if rm && matches!(end, End::Code(_)) {
        let to = format!("to remove {}", made.name);
        wait::heard(x, &to, &ends.gone, GONE, now.came);
    }
    Ok(end)
}

/// How a session ended in which the keys that leave it were typed. The program may have read them itself, or ended just
/// then: it was left only when it is awake a moment later too, and no code was heard.
fn settled(x: &Run<'_, '_>, place: &Place, made: &Container, from: &Receiver<i32>) -> Option<End> {
    match from.recv_timeout(SETTLES) {
        Ok(code) => return Some(End::Code(code)),
        Err(RecvTimeoutError::Disconnected) => std::thread::sleep(SETTLES),
        Err(RecvTimeoutError::Timeout) => {}
    }
    let c = kept(x, place, made).filter(container::is_awake)?;
    Some(End::Detached(Box::new(c)))
}

/// Waits for the code, for as long as the program runs. Nothing is said of that; only of an engine that is late to say how
/// a program ended.
fn code(
    x: &mut Run<'_, '_>,
    place: &Place,
    made: &Container,
    from: &Receiver<i32>,
    now: &mut Meanwhile<'_>,
) -> Result<End, Problem> {
    let (since, mut looked) = (Instant::now(), false);
    loop {
        match from.recv_timeout(TICK) {
            Ok(code) => return Ok(End::Code(code)),
            Err(RecvTimeoutError::Disconnected) => {
                let code = recorded(x, place, made).ok_or_else(|| unheard(made, x))?;
                return Ok(End::Code(code));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        match carry::heeds(x, (now.came)(), false, now.tick) {
            None => {}
            Some(Over::Told(signal)) => return Ok(End::Told(signal)),
            Some(_) => return Ok(End::Left),
        }
        if !looked && since.elapsed() >= LATE {
            looked = true;
            let c = kept(x, place, made);
            if c.is_none_or(|c| c.phase == ContainerPhase::Exited) {
                let line = engine::late_notice(&format!("to say how {} ended", made.name));
                carry::go_on(x, Next::Say(Line::of(line)));
            }
        }
    }
}

/// `made` as the engine has it now.
fn kept(x: &Run<'_, '_>, place: &Place, made: &Container) -> Option<Container> {
    find(&mut Conn::quick(x, place)?, &made.id, x.inv).ok()
}

/// The code on the record of a container that is kept.
fn recorded(x: &Run<'_, '_>, place: &Place, made: &Container) -> Option<i32> {
    let c = kept(x, place, made)?;
    c.exit_code.filter(|_| c.phase == ContainerPhase::Exited)
}

fn unheard(made: &Container, x: &Run<'_, '_>) -> Problem {
    let p = verbs::end_unknown(&made.name, x.inv);
    Problem {
        code: Code::of(p.code.id, CANNOT_RUN, p.code.kind),
        ..p
    }
}
