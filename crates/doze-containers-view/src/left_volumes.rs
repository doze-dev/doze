//! The unnamed volumes that a removed container leaves behind: an image's `VOLUME` makes one, `rm` keeps it unless `-v`
//! is given, and afterwards nothing of the engine's says whose it was.

use crate::Container;
use crate::invocation::Invocation;
use crate::text::Line;
use doze_containers_proto::control::VolumeView;
use std::collections::BTreeMap;

/// Whose an unnamed volume was, by its name.
pub type Origins = BTreeMap<String, Origin>;

/// The container that an unnamed volume was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// Its name.
    pub container: String,
    /// The image it was made from.
    pub image: String,
}

/// The volumes of `all` that nobody named and nothing but `c` uses. None of a doze stack's: its data is found again by
/// its stack, and no clean-up takes it.
#[must_use]
pub fn of<'a>(c: &Container, all: &'a [VolumeView]) -> Vec<&'a VolumeView> {
    if c.owner.stack().is_some() {
        return Vec::new();
    }
    let its = |v: &&VolumeView| v.anonymous && v.used_by == [c.id.as_str()];
    all.iter().filter(its).collect()
}

/// An unnamed volume's name as short as it is shown, which the commands take.
#[must_use]
pub fn short(name: &str) -> String {
    name.chars().take(12).collect()
}

/// `web's unnamed volume 6bb942bdb3cc stays, with 39 MB. Remove it: dzc volume rm 6bb942bdb3cc`: said after `rm`.
#[must_use]
pub fn stays(container: &str, left: &[&VolumeView], inv: &Invocation) -> Option<Line> {
    if left.is_empty() {
        return None;
    }
    let names: Vec<String> = left.iter().map(|v| short(&v.name)).collect();
    let names = names.join(" ");
    let held = match left.iter().any(|v| v.bytes > 0) {
        false => String::new(),
        true => format!(
            ", with {}",
            crate::volumes::held(left.iter().map(|v| v.bytes))
        ),
    };
    let (volumes, them) = match left {
        [_] => (format!("volume {names} stays"), "it"),
        _ => (format!("volumes {names} stay"), "them"),
    };
    Some(
        Line::of(format!(
            "{container}'s unnamed {volumes}{held}. Remove {them}: "
        ))
        .cool(inv.cmd(&format!("volume rm {names}"))),
    )
}

/// What a clean-up says of an unnamed volume: `unnamed, of web (nginx:alpine)`.
#[must_use]
pub fn from(origin: Option<&Origin>) -> String {
    match origin {
        Some(o) => format!(
            "unnamed, of {} ({})",
            o.container,
            crate::stock::short(&o.image)
        ),
        None => "unnamed: its container is gone, and which it was is not known".to_owned(),
    }
}
