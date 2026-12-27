//! `open <container>`: how to reach a container (docs/containers/addresses.md). A web server opens in the browser at
//! its `.doze` name (`--url`: the address alone, to copy; `-o json`, for programs, opens nothing); anything else is not a page, so nothing opens: its address
//! and how to connect are printed (`psql -h db.containers.doze -p 5432 -U postgres`). Reads the engine's stored state:
//! `container.list` never wakes the VM; the connection wakes the container.

use super::Run;
use crate::out::{Done, Outcome, Render, doc, object};
use crate::paint::Paint;
use crate::place::{self, Conn};
use doze_containers_view::problem::codes;
use doze_containers_view::{Container, Here};
use doze_containers_view::{Problem, address, names};
use serde_json::{Value, json};

/// What `open` says: the address (with its scheme for a web server), how to connect to anything else, and notes.
struct Reached {
    container: String,
    address: address::Address,
    connect: Option<String>,
    notes: Vec<String>,
}

impl Render for Reached {
    fn human(&self, p: Paint) -> String {
        match &self.connect {
            Some(line) => format!(
                "{}
{} {}
",
                self.address.shown,
                p.dim("connect"),
                p.cmd(line)
            ),
            None => format!(
                "{}
",
                self.address.copy
            ),
        }
    }
    fn notes(&self, p: Paint) -> String {
        self.notes
            .iter()
            .map(|n| {
                format!(
                    "{} {n}
",
                    p.warn("!")
                )
            })
            .collect()
    }
    fn doc(&self) -> Value {
        doc(
            "ContainerAddress",
            object(json!({
                "container": self.container,
                "address": self.address.shown,
                "url": self.address.web.then(|| self.address.copy.clone()),
                "web": self.address.web,
                "connect": self.connect,
                "addresses": std::iter::once(&self.address.shown).chain(&self.address.more).collect::<Vec<_>>(),
            })),
        )
    }
}

pub(crate) fn run(x: &mut Run<'_, '_>, asked: &str, url_only: bool) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let all = super::told(x, conn.containers()?);
    let c = find(&all, asked).ok_or_else(|| {
        Problem::new(codes::ENGINE_NO_SUCH, format!("no container {asked}"))
            .fix(format!("{} lists them", x.inv.cmd("")))
    })?;
    let here = here(x);
    let a = address::of(c, here).ok_or_else(|| {
        Problem::new(codes::NOTHING_TO_DO, names::nothing_to_open(c, here, x.inv))
    })?;
    let mut notes = names::refused(c);
    notes.extend(a.note.map(str::to_owned));
    let connect = address::connect(c, &a);
    if a.web && !url_only && !x.mode.v2 {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let opened =
            x.io.host
                .output(std::path::Path::new(opener), std::slice::from_ref(&a.copy));
        if !matches!(opened, Ok((0, _))) {
            notes.push(format!(
                "{opener} did not open it: open {} yourself",
                a.copy
            ));
        }
    } else if !a.web && !url_only {
        notes.push(format!(
            "{} is not a web server: nothing to open in a browser",
            c.name
        ));
    }
    Ok(Done::ok(Reached {
        container: c.name.clone(),
        address: a,
        connect: connect.filter(|_| !url_only),
        notes,
    }))
}

/// The container `asked` names: its name, its `.doze` name (with or without `.containers.doze`), or the start of its
/// id.
pub(crate) fn find<'a>(all: &'a [Container], asked: &str) -> Option<&'a Container> {
    let asked = asked.trim().trim_end_matches('.').to_ascii_lowercase();
    let host = |c: &Container| names::name_of(c).map(str::to_owned);
    all.iter()
        .find(|c| c.name.to_ascii_lowercase() == asked)
        .or_else(|| {
            all.iter().find(|c| {
                host(c).is_some_and(|h| h == asked || h == format!("{asked}.{}", names::ZONE))
            })
        })
        .or_else(|| {
            (asked.len() >= 4)
                .then(|| all.iter().find(|c| c.id.starts_with(&asked)))
                .flatten()
        })
}

/// How far a `.doze` name gets on this machine: what every address a command says follows.
pub(crate) fn here(x: &Run<'_, '_>) -> Here {
    x.io.host.names_here(&x.io.home)
}
