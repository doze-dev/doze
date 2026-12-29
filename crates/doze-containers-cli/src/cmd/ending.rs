//! How the container of an attached `run` ends, listened for before it starts: one that is removed as it ends says it to
//! nobody who asks after. A code that is not heard is an error, never 0.

use super::Run;
use super::stream::CANNOT_RUN;
use super::verbs::find;
use super::wait::{self, Heard};
use crate::place::{Conn, Place};
use doze_containers_client::control::ContainerPhase;
use doze_containers_client::docker::{Docker, Ended};
use doze_containers_view::problem::{Code, Problem};
use doze_containers_view::{Container, container, verbs};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// How long a run with a terminal waits for its container to end after its output did, before it is looked at whether it
/// was left running (ctrl-p ctrl-q).
const DETACHED: Duration = Duration::from_secs(1);

/// How long a container that has ended has to be gone, with `--rm`: its name is free then.
const GONE: Duration = Duration::from_secs(10);

/// What is heard of a container's end, on a thread of its own.
pub(super) struct Listening {
    code: Receiver<i32>,
    gone: Receiver<()>,
}

/// How a run ended.
pub(super) enum End {
    Code(i32),
    /// Left with ctrl-p ctrl-q: the container, which runs on.
    Detached(Box<Container>),
    /// Ctrl-C while it was waited for.
    Pressed,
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

/// The end of `made`, whose output is over.
pub(super) fn of(
    x: &mut Run<'_, '_>,
    place: &Place,
    (made, tty, rm): (&Container, bool, bool),
    ends: &Listening,
) -> Result<End, Problem> {
    let to = format!("to say how {} ended", made.name);
    let soon = tty.then(|| ends.code.recv_timeout(DETACHED).ok()).flatten();
    let code = match soon {
        Some(code) => code,
        None => {
            let now = tty.then(|| kept(x, place, made)).flatten();
            if let Some(c) = now.filter(container::is_awake) {
                return Ok(End::Detached(Box::new(c)));
            }
            match wait::heard(x, &to, &ends.code, None) {
                Heard::Said(code) => code,
                Heard::Pressed => return Ok(End::Pressed),
                Heard::Nothing => recorded(x, place, made).ok_or_else(|| unheard(made, x))?,
            }
        }
    };
    if rm {
        let to = format!("to remove {}", made.name);
        wait::heard(x, &to, &ends.gone, Some(GONE));
    }
    Ok(End::Code(code))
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
