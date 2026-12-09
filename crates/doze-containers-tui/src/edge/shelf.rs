//! The images, the volumes and cleaning, at the edge. Reading them (`image.list`, `volume.list`, `disk.usage`,
//! `disk.reclaim` as a dry run) wakes nothing; a removal is sent only for a question the person answered.

use super::engine::Reach;
use crate::msg::{Cmd, Msg};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, Op};
use doze_containers_client::{Client, Fault};
use doze_containers_view::top::shelf_view;

/// What the engine keeps beside containers.
pub(super) fn read(c: &mut Client) -> Result<Msg, Fault> {
    let images = match c.call(Op::ImageList)? {
        Answer::Images(list) => list,
        _ => Vec::new(),
    };
    let volumes = match c.call(Op::VolumeList)? {
        Answer::Volumes(list) => list,
        _ => Vec::new(),
    };
    let disk = match c.call(Op::DiskUsage) {
        Ok(Answer::Disk(d)) => Some(d),
        _ => None,
    };
    let mut dry = |volumes| match c.call(Op::DiskReclaim {
        dry_run: true,
        volumes,
    }) {
        Ok(Answer::Reclaimed(r)) => Some(r),
        _ => None,
    };
    let (would, would_all) = (dry(false), dry(true));
    Ok(Msg::Shelf {
        images,
        volumes,
        disk,
        would,
        would_all,
    })
}

impl Reach {
    /// One removal the person asked for, on a connection of its own: what it did is said, and the shelf is read
    /// again so the screen shows what is left.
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
        if let Ok(msg) = read(&mut client) {
            let _ = self.tx.send(msg);
        }
    }
}
