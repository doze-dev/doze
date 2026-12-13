//! Removing images and volumes, and cleaning, at the edge (reading them is the snapshot's): a removal is sent
//! only for a question the person answered; what it changed comes back as the engine's events.

use super::engine::Reach;
use crate::msg::{Cmd, Msg};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, Op};

use doze_containers_view::top::shelf_view;

impl Reach {
    /// One removal the person asked for, on a connection of its own: what it did is said; what is left comes as
    /// the engine's events.
    pub(super) fn change(&self, cmd: &Cmd) {
        let (op, name) = match cmd {
            Cmd::RemoveImage(image) => (
                Op::ImageRemove {
                    image: image.clone(),
                },
                image,
            ),
            Cmd::RemoveVolume(name) => (Op::VolumeRemove { name: name.clone() }, name),
            Cmd::Clean { volumes } => {
                let op = Op::DiskReclaim {
                    dry_run: false,
                    volumes: *volumes,
                };
                return self.done(op, |answer| match answer {
                    Answer::Reclaimed(went) => Some(Msg::Cleaned(went)),
                    _ => None,
                });
            }
            _ => return,
        };
        let said = shelf_view::removed(name);
        // An image a container uses that the table did not know of: the engine's refusal is Docker's words, by id.
        let refused =
            matches!(cmd, Cmd::RemoveImage(_)).then(|| shelf_view::image_in_use_unknown(name));
        self.done_or(op, |_| Some(Msg::Said(said)), refused);
    }

    fn done(&self, op: Op, say: impl FnOnce(Answer) -> Option<Msg>) {
        self.done_or(op, say, None);
    }

    /// Carries out `op`; `in_use` is said in place of the engine's refusal when it refuses as a conflict.
    fn done_or(&self, op: Op, say: impl FnOnce(Answer) -> Option<Msg>, in_use: Option<String>) {
        let mut client = match self.connect() {
            Ok(c) => c,
            Err(why) => {
                let _ = self.tx.send(Msg::Refused(why));
                return;
            }
        };
        match client.call(op) {
            Ok(answer) => {
                if let Some(msg) = say(answer) {
                    let _ = self.tx.send(msg);
                }
            }
            Err(f) => {
                let why = match in_use {
                    Some(said) if f.code == ErrorCode::Conflict => said,
                    _ => f.message,
                };
                let _ = self.tx.send(Msg::Refused(why));
            }
        }
    }
}
