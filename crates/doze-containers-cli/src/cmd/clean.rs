//! `disk` (`disk.usage`, with what the image and volume lists add) and `clean` (`disk.reclaim`): what would go,
//! then, after a yes, what went. Volumes go only when named, and only with their word typed (or `-y --force`).
//! Nothing here wakes the VM except a volume really going while it sleeps.

use super::Run;
use crate::args::Clean;
use crate::out::{Done, Outcome};
use crate::place::{self, Conn};
use crate::render::disk::{Disk, Reclaim};
use doze_containers_client::control::{Answer, DiskReclaimView, Op};
use doze_containers_view::disk::{Counts, VOLUMES_WORD, YES_QUESTION};
use doze_containers_view::problem::{self, Problem};

fn reclaim(conn: &mut Conn, dry_run: bool, volumes: bool) -> Result<DiskReclaimView, Problem> {
    match conn.call(Op::DiskReclaim { dry_run, volumes })? {
        Answer::Reclaimed(r) => Ok(r),
        _ => Err(problem::unexpected("disk.reclaim")),
    }
}

/// `disk`: from the engine's kept totals and lists; never wakes anything. A list the engine does not answer is
/// left unsaid.
pub(crate) fn disk(x: &mut Run<'_, '_>) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let view = conn.disk()?;
    let unused = reclaim(&mut conn, true, true).ok();
    let counts = Counts {
        images: match conn.try_call(Op::ImageList) {
            Ok(Answer::Images(i)) => Some(i.len()),
            _ => None,
        },
        volumes: match conn.try_call(Op::VolumeList) {
            Ok(Answer::Volumes(v)) => Some(v.len()),
            _ => None,
        },
        unused_image_bytes: unused
            .as_ref()
            .map(|r| r.images.iter().map(|i| i.bytes).sum()),
        unused_volumes: unused.as_ref().map(|r| r.volumes.len()),
    };
    Ok(Done::ok(Disk { view, counts }))
}

/// `clean [--dry-run] [--volumes]`.
pub(crate) fn clean(x: &mut Run<'_, '_>, a: &Clean) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let view = reclaim(&mut conn, true, a.volumes)?;
    // Without --volumes a person is told how many they could add; a document says only what was asked.
    let unused_volumes = (!a.volumes && !x.mode.v2)
        .then(|| reclaim(&mut conn, true, true).ok().map(|r| r.volumes.len()))
        .flatten();
    let planned = Reclaim {
        view,
        preview: a.dry_run,
        volumes: a.volumes,
        unused_volumes,
        now_ms: x.now_ms(),
        origins: super::left_volumes::read(&x.io.home),
    };
    let plan = planned.plan();
    if a.dry_run || plan.nothing() {
        return Ok(Done::ok(planned));
    }
    let agreed = if plan.takes_volumes() {
        (x.mode.yes && a.force)
            .then_some(true)
            .or_else(|| x.typed(&plan.warning(), &plan.typed_question(), VOLUMES_WORD))
    } else {
        x.mode
            .yes
            .then_some(true)
            .or_else(|| x.confirm(&plan.warning(), YES_QUESTION))
    };
    match agreed {
        Some(true) => {}
        Some(false) => return Err(Problem::declined("nothing removed")),
        None => return Err(plan.needs_a_yes(x.inv)),
    }
    let view = reclaim(&mut conn, false, a.volumes)?;
    Ok(Done::ok(Reclaim { view, ..planned }))
}
