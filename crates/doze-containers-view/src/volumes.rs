//! What the volumes' command (`dzc volume`) says: whose a volume is, what is lost with it, and why it is refused.

use crate::format::{bytes, count};
use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use crate::stock::VolumeRow;
use crate::text::Line;
use crate::{Container, shelf, verbs};
use doze_containers_proto::control::{ContainerPhase, VolumeView};
use doze_containers_proto::labels;
use doze_display::Tone;

/// The question before volumes go.
pub const QUESTION: &str = "Remove for good?";

/// The volume that `name` names: by its name, or by the start of an unnamed one's.
#[must_use]
pub fn named<'a>(all: &'a [VolumeView], name: &str) -> Option<&'a VolumeView> {
    let whole = all.iter().find(|v| v.name == name);
    whole.or_else(|| {
        let mut starts = all
            .iter()
            .filter(|v| v.anonymous && name.len() >= 4 && v.name.starts_with(name));
        starts.next().filter(|_| starts.next().is_none())
    })
}

/// There is no volume `name`.
#[must_use]
pub fn no_such(name: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_NO_SUCH,
        format!("there is no volume called {name}"),
    )
    .fix(format!("{}   (lists them)", inv.cmd("volume ls")))
}

/// Those of `containers` that mount `v`.
#[must_use]
pub fn users<'a>(v: &VolumeView, containers: &'a [Container]) -> Vec<&'a Container> {
    let uses = |c: &&Container| v.used_by.iter().any(|id| *id == c.id || *id == c.name);
    containers.iter().filter(uses).collect()
}

/// Said for the size of what was not measured.
pub const UNKNOWN: &str = "size not known";

/// What volumes of these sizes hold together. The engine measures a volume while it is awake and says nothing of one it
/// has not measured but a size of 0, so a 0 is never called empty: `48 MB`, `48 MB and 1 not measured`, `size not known`.
#[must_use]
pub fn held(sizes: impl IntoIterator<Item = u64>) -> String {
    let (mut sum, mut unknown, mut all) = (0_u64, 0_usize, 0_usize);
    for size in sizes {
        sum = sum.saturating_add(size);
        unknown += usize::from(size == 0);
        all += 1;
    }
    match unknown {
        0 => bytes(sum),
        n if n == all => UNKNOWN.to_owned(),
        n => format!("{} and {n} not measured", bytes(sum)),
    }
}

/// What `v` holds, as it is known: `holds 48 MB`, or that it may hold data.
#[must_use]
pub fn holds(v: &VolumeView) -> String {
    match v.bytes {
        0 => "may hold data (its size is not known)".to_owned(),
        n => format!("holds {}", bytes(n)),
    }
}

/// `v` is not removed: `containers` has what uses it.
#[must_use]
pub fn in_use(v: &VolumeView, containers: &[Container], inv: &Invocation) -> Problem {
    let by = shelf::mounted_by(&v.used_by, containers).join(", ");
    let name = VolumeRow::of(v).name;
    let p = Problem::new(
        codes::ENGINE_REFUSED,
        format!("{name} is used by {by}, so it stays"),
    )
    .note(format!("it {}", holds(v)));
    match users(v, containers).first() {
        Some(c) => match verbs::stack_of(c) {
            Some((stack, block)) => p.fix(format!(
                "doze reset {block}   (in {stack}'s folder: deletes its data, and it starts empty)"
            )),
            None => p
                .note("files written in a container go with it")
                .fix(inv.cmd(&format!("rm {}   (then remove the volume)", c.name))),
        },
        None => p,
    }
}

/// What is lost when `going` go, a line each.
#[must_use]
pub fn warning(going: &[&VolumeView]) -> Vec<Line> {
    let mut out: Vec<Line> = going
        .iter()
        .map(|v| {
            let l = Line::new().span(Tone::Warn, "! ").text(format!(
                "{} {}",
                VolumeRow::of(v).name,
                holds(v)
            ));
            match v.labels.get(labels::STACK) {
                Some(stack) => l.text(format!(": the data of the doze stack {stack}")),
                None => l,
            }
        })
        .collect();
    out.push(Line::new().dim(match going.len() {
        1 => "  No container uses it. This cannot be undone.",
        _ => "  No container uses them. This cannot be undone.",
    }));
    out
}

/// There is nobody to ask.
#[must_use]
pub fn needs_a_yes(going: &[&VolumeView], inv: &Invocation) -> Problem {
    let names: Vec<&str> = going.iter().map(|v| v.name.as_str()).collect();
    let held: Vec<String> = going
        .iter()
        .map(|v| format!("{} {}", VolumeRow::of(v).name, holds(v)))
        .collect();
    Problem::new(
        codes::NEEDS_YES,
        format!("{}: removing it needs a yes", held.join(", ")),
    )
    .fix(inv.cmd(&format!("volume rm {} -y", names.join(" "))))
}

/// The first of `containers` that uses `v` and may write to it now.
#[must_use]
pub fn writer<'a>(v: &VolumeView, containers: &'a [Container]) -> Option<&'a Container> {
    use ContainerPhase::{Dozing, Running, Waking};
    let mut all = users(v, containers).into_iter();
    all.find(|c| matches!(c.phase, Running | Waking | Dozing))
}

/// `v` is not copied while `by` may write to it.
#[must_use]
pub fn being_written(v: &VolumeView, by: &Container, inv: &Invocation) -> Problem {
    let p = Problem::new(
        codes::ENGINE_REFUSED,
        format!(
            "{} still runs and uses {}: a copy made now may be half written",
            by.name,
            VolumeRow::of(v).name
        ),
    )
    .note("--force copies it all the same: right for files that nobody is changing");
    match verbs::stack_of(by) {
        Some((stack, block)) => p.fix(format!(
            "doze off {block}   (in {stack}'s folder; then copy, and `doze on {block}`)"
        )),
        None => p.fix(inv.cmd(&format!("stop {}   (then copy)", by.name))),
    }
}

/// `2 volumes · 48 MB`; the sum only when one of them was measured.
#[must_use]
pub fn summary(all: &[VolumeView]) -> String {
    let n = count(all.len(), "volume", "volumes");
    match all.iter().any(|v| v.bytes > 0) {
        _ if all.is_empty() => "no volumes yet".to_owned(),
        false => n,
        true => format!("{n} · {}", held(all.iter().map(|v| v.bytes))),
    }
}

/// What stands for the size of `v` in the list.
#[must_use]
pub fn size(v: &VolumeView) -> String {
    match v.bytes {
        0 => "-".to_owned(),
        n => bytes(n),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::container::tests::{container, stack};

    fn volume(name: &str, bytes: u64) -> VolumeView {
        VolumeView {
            name: name.into(),
            bytes,
            used_by: Vec::new(),
            anonymous: false,
            labels: Default::default(),
        }
    }

    #[test]
    fn an_unnamed_volume_is_named_by_its_start_and_no_other_is() {
        let mut all = vec![volume("pgdata", 1), volume(&"ab".repeat(32), 1)];
        all[1].anonymous = true;
        assert_eq!(named(&all, "pgdata").unwrap().bytes, 1);
        assert!(named(&all, "pgda").is_none());
        assert!(named(&all, "abab").unwrap().anonymous);
        assert!(named(&all, "ab").is_none(), "too short to mean one");
    }

    #[test]
    fn a_used_volume_says_by_whom_and_the_way_out() {
        let db = container("db", ContainerPhase::Asleep);
        let mut v = volume("pgdata", 48 << 20);
        v.used_by = vec![db.id.clone()];
        let mut all = vec![db];
        let p = in_use(&v, &all, &Invocation::DZC);
        assert_eq!(p.message, "pgdata is used by db, so it stays");
        assert_eq!(
            p.notes,
            ["it holds 48 MB", "files written in a container go with it"]
        );
        assert!(p.fix.unwrap().starts_with("dzc rm db"));
        assert!(writer(&v, &all).is_none(), "one that sleeps writes nothing");
        all[0].phase = ContainerPhase::Dozing;
        let by = writer(&v, &all).unwrap();
        assert!(
            being_written(&v, by, &Invocation::DZC)
                .message
                .contains("half written")
        );
        stack(&mut all[0], "shop");
        let fix = in_use(&v, &all, &Invocation::DZC).fix.unwrap();
        assert!(fix.starts_with("doze reset "), "{fix}");
    }

    #[test]
    fn what_was_not_measured_is_not_said_to_be_nothing() {
        assert_eq!(summary(&[volume("a", 0)]), "1 volume");
        let both = [volume("a", 0), volume("b", 48 << 20)];
        assert_eq!(summary(&both), "2 volumes · 48 MB and 1 not measured");
        assert_eq!(held([0, 0]), "size not known");
        assert_eq!(held([1 << 20, 47 << 20]), "48 MB");
        assert_eq!(held([]), "0 B");
        assert_eq!(VolumeRow::of(&both[0]).size, "-");
        assert_eq!(
            shelf::volumes_summary(&both),
            "2 · 48 MB and 1 not measured"
        );
        assert_eq!(shelf::volumes_summary(&both[..1]), "1 · size not known");
    }

    /// A size of nothing is one that was not measured: it is not said to be empty.
    #[test]
    fn what_is_lost_is_said_first() {
        let mut shop = volume("shop_pg", 0);
        shop.labels.insert(labels::STACK.into(), "shop".into());
        let plain: Vec<String> = warning(&[&volume("a", 48 << 20), &shop])
            .iter()
            .map(Line::plain)
            .collect();
        assert_eq!(plain[0], "! a holds 48 MB");
        assert_eq!(
            plain[1],
            "! shop_pg may hold data (its size is not known): the data of the doze stack shop"
        );
        let p = needs_a_yes(&[&shop], &Invocation::DZC);
        assert_eq!(p.code.exit, 9);
        assert_eq!(p.fix.unwrap(), "dzc volume rm shop_pg -y");
    }
}
