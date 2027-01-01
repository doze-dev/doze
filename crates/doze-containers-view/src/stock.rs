//! What the engine keeps: an image's row and a volume's, for the surfaces that list them (the terminal UI, the
//! app's Containers tab).

use crate::Container;
use crate::format::{bytes, span};
use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use doze_containers_proto::control::{ImageView, VolumeView};
use doze_order::Order;

/// When an image came, said with how when it was not by a pull (`ImageView::origin`): `2 days ago` for a pulled
/// one, `loaded 2 days ago`, `built 41m ago`, `committed …`, `pushed …`. `when` is the time already written in the
/// surface's own way. A `docker load` is never said to be pulled.
#[must_use]
pub fn came(i: &ImageView, when: String) -> String {
    match i
        .origin
        .as_deref()
        .filter(|o| !o.is_empty() && *o != "pulled")
    {
        Some(how) => format!("{how} {when}"),
        None => when,
    }
}

/// One image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRow {
    /// Its first name, or its digest cut short when nothing names it.
    pub name: String,
    /// How many other names point at it.
    pub more_names: usize,
    /// What only it holds on disk (`412 MB`).
    pub size: String,
    /// What it shares with other images, when it shares anything.
    pub shared: Option<String>,
    /// How long ago it came (`3d4h`), with how when not by a pull (`loaded 3d4h`).
    pub pulled: String,
    /// `linux/arm64`.
    pub platform: String,
}

impl ImageRow {
    /// The row of `i`, as of `now_ms`.
    #[must_use]
    pub fn of(i: &ImageView, now_ms: u64) -> ImageRow {
        let digest = i.digest.to_string();
        ImageRow {
            name: i.references.first().map_or_else(
                || format!("{} (untagged)", digest.chars().take(19).collect::<String>()),
                |r| short(r).to_owned(),
            ),
            more_names: i.references.len().saturating_sub(1),
            size: bytes(i.unique_bytes),
            shared: (i.shared_bytes > 0).then(|| bytes(i.shared_bytes)),
            pulled: came(i, span(now_ms.saturating_sub(i.pulled_ms))),
            platform: i.platform.to_string(),
        }
    }
}

/// An image's name as people type it: Docker Hub's own address and `library/` left off.
#[must_use]
pub fn short(reference: &str) -> &str {
    reference
        .strip_prefix("docker.io/")
        .map_or(reference, |r| r.strip_prefix("library/").unwrap_or(r))
}

/// Whether `i` is the image a person means by `asked`: one of its names, or the start of its digest.
fn is(i: &ImageView, asked: &str) -> bool {
    let bare = short(asked);
    let digest = i.digest.to_string();
    let hex = asked.strip_prefix("sha256:").unwrap_or(asked);
    i.references
        .iter()
        .any(|r| short(r) == bare || short(r).strip_suffix(":latest") == Some(bare))
        || (hex.len() >= 4 && digest.trim_start_matches("sha256:").starts_with(hex))
}

/// The containers that use the image `asked`, by name.
#[must_use]
pub fn users_of(asked: &str, images: &[ImageView], containers: &[Container]) -> Vec<String> {
    let used_by = images.iter().find(|i| is(i, asked));
    let ids = used_by.and_then(|i| i.used_by.as_ref());
    let mut names: Vec<String> = containers
        .iter()
        .filter(|c| ids.is_some_and(|ids| ids.contains(&c.id)))
        .map(|c| c.name.clone())
        .collect();
    names.order();
    names
}

/// `rmi` of an image that the containers `users` were made from. `None` when none is known to be.
#[must_use]
pub fn image_in_use(asked: &str, users: &[String], inv: &Invocation) -> Option<Problem> {
    if users.is_empty() {
        return None;
    }
    let said = format!(
        "{asked} stays: {} made from it",
        match users {
            [one] => format!("{one} is"),
            all => format!("{} are", all.join(", ")),
        }
    );
    Some(
        Problem::new(codes::ENGINE_REFUSED, said)
            .note("an image goes once no container uses it")
            .note(crate::verbs::FILES_GO)
            .fix(inv.cmd(&format!("rm {}", users.join(" ")))),
    )
}

/// No image by that name.
#[must_use]
pub fn no_such_image(asked: &str, inv: &Invocation) -> Problem {
    Problem::new(codes::ENGINE_NO_SUCH, format!("there is no image {asked}")).fix(inv.cmd("images"))
}

/// One volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeRow {
    /// Its name; an unnamed one's is cut short.
    pub name: String,
    /// What it holds (`2.6 GB`), `-` while that is not known.
    pub size: String,
    /// `used by pg`, `used by 3 containers`, or `not used by any container`.
    pub used: String,
    /// Whether nothing mounts it: what `clean --volumes` would take.
    pub unused: bool,
}

impl VolumeRow {
    /// The row of `v`.
    #[must_use]
    pub fn of(v: &VolumeView) -> VolumeRow {
        VolumeRow {
            name: if v.anonymous {
                format!("{} (unnamed)", v.name.chars().take(12).collect::<String>())
            } else {
                v.name.clone()
            },
            size: crate::volumes::size(v),
            used: match v.used_by.as_slice() {
                [] => "not used by any container".to_owned(),
                [one] => format!("used by {one}"),
                many => format!("used by {} containers", many.len()),
            },
            unused: v.used_by.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_says_who_uses_it_and_an_unnamed_one_is_cut_short() {
        let mut v = VolumeView {
            name: "pgdata".into(),
            bytes: 3 << 30,
            used_by: vec!["pg".into()],
            anonymous: false,
            labels: std::collections::BTreeMap::new(),
        };
        let row = VolumeRow::of(&v);
        assert_eq!(
            (
                row.name.as_str(),
                row.size.as_str(),
                row.used.as_str(),
                row.unused
            ),
            ("pgdata", "3.0 GB", "used by pg", false)
        );
        v.used_by.clear();
        v.anonymous = true;
        v.name = "0123456789abcdef0123456789abcdef".into();
        let row = VolumeRow::of(&v);
        assert_eq!(row.name, "0123456789ab (unnamed)");
        assert_eq!(
            (row.used.as_str(), row.unused),
            ("not used by any container", true)
        );
    }

    #[test]
    fn an_image_shows_its_first_name_and_what_only_it_holds() {
        let digest = format!("sha256:{}", "ab".repeat(32));
        let text = format!(
            r#"{{"digest":"{digest}","references":["postgres:17","pg:latest"],"platform":{{"os":"linux","architecture":"arm64"}},"unique_bytes":460000000,"shared_bytes":0,"pulled_ms":1000}}"#
        );
        let mut i: ImageView = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
        let row = ImageRow::of(&i, 1000 + 7_200_000);
        assert_eq!(
            (
                row.name.as_str(),
                row.more_names,
                row.size.as_str(),
                row.pulled.as_str()
            ),
            ("postgres:17", 1, "439 MB", "2h")
        );
        assert_eq!(row.shared, None);
        for (origin, said) in [
            (Some("loaded"), "loaded 2h"),
            (Some("built"), "built 2h"),
            (Some("committed"), "committed 2h"),
            (Some("pushed"), "pushed 2h"),
            (Some("pulled"), "2h"),
            (None, "2h"),
        ] {
            i.origin = origin.map(str::to_owned);
            assert_eq!(ImageRow::of(&i, 1000 + 7_200_000).pulled, said);
        }
        i.references.clear();
        assert_eq!(ImageRow::of(&i, 0).name, "sha256:abababababab (untagged)");
    }
}
