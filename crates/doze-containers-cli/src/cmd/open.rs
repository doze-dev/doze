//! `open <container>`: a container by its `.doze` name, in the browser (`--url`: the address alone, to copy). The name
//! comes first and its port only when nothing holds doze's front door (a CLI-only install with no stack up). Reads the
//! engine's stored state: `container.list` never wakes the VM; the browser's connection wakes the container.

use super::Run;
use crate::out::{Done, Outcome};
use crate::place::{Conn, Place};
use crate::render::socket::Env;
use doze_containers_client::control::ContainerView;
use doze_containers_view::problem::codes;
use doze_containers_view::{Problem, names};

/// The containers engine's zone.
const ZONE: &str = "containers.doze";

pub(crate) fn run(x: &mut Run<'_, '_>, asked: &str, url_only: bool) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let all = conn.containers()?;
    let c = find(&all, asked).ok_or_else(|| {
        Problem::new(codes::ENGINE_NO_SUCH, format!("no container {asked}"))
            .fix(format!("{} lists them", x.inv.cmd("")))
    })?;
    let fronted = front_door_held(x);
    let url = names::url(c, fronted).ok_or_else(|| {
        Problem::new(
            codes::NOTHING_TO_DO,
            names::nothing_to_open(&c.name, fronted),
        )
    })?;
    let mut notes = names::refused(c);
    if !fronted && names::name_of(c).is_some() {
        notes.push(names::NO_FRONT_DOOR.to_owned());
    }
    if !url_only {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let opened =
            x.io.host
                .output(std::path::Path::new(opener), std::slice::from_ref(&url));
        if !matches!(opened, Ok((0, _))) {
            notes.push(format!("{opener} did not open it: open {url} yourself"));
        }
    }
    Ok(Done::ok(Env {
        host: url.clone(),
        text: format!("{url}\n"),
        note: (!notes.is_empty()).then(|| notes.join("\n  ")),
    }))
}

/// The container `asked` names: its name, its `.doze` name (with or without `.containers.doze`), or the start of its
/// id.
fn find<'a>(all: &'a [ContainerView], asked: &str) -> Option<&'a ContainerView> {
    let asked = asked.trim().trim_end_matches('.').to_ascii_lowercase();
    let host = |c: &ContainerView| names::name_of(c).map(str::to_owned);
    all.iter()
        .find(|c| c.name.to_ascii_lowercase() == asked)
        .or_else(|| {
            all.iter()
                .find(|c| host(c).is_some_and(|h| h == asked || h == format!("{asked}.{ZONE}")))
        })
        .or_else(|| {
            (asked.len() >= 4)
                .then(|| all.iter().find(|c| c.id.starts_with(&asked)))
                .flatten()
        })
}

/// Whether a doze program holds the front door here: the registry under the Doze home names its holder.
fn front_door_held(x: &Run<'_, '_>) -> bool {
    let Some(home) = crate::system::home(x.io.host) else {
        return false;
    };
    let file =
        x.io.host
            .system_file(&home.join("names.json").to_string_lossy());
    std::fs::read(file)
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|v| v.get("_ingress").is_some())
}
