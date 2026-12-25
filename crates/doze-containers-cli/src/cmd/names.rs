//! `names`: every address the containers answer at, from the engine's stored state (`container.list` never wakes
//! the VM). A name a label asked for and was refused is said under the table with why.

use super::Run;
use crate::out::{Done, Outcome, Render, list, object};
use crate::paint::Paint;
use crate::place::{Conn, Place};
use crate::table::{self, Give};
use doze_containers_view::names::{self, Listed};
use doze_containers_view::{Invocation, Line};
use serde_json::{Value, json};

struct Names {
    rows: Vec<Listed>,
    refused: Vec<String>,
    /// Said once when names need their port: nothing holds the front door.
    unfronted: bool,
    inv: Invocation,
}

impl Render for Names {
    fn human(&self, p: Paint) -> String {
        if self.rows.is_empty() {
            return format!("  {}\n", names::NONE_LISTED);
        }
        let rows: Vec<Vec<Line>> = self
            .rows
            .iter()
            .map(|r| {
                let address = if r.web {
                    Line::new().cool(&r.address)
                } else {
                    Line::of(&r.address)
                };
                let (word, mark) = r.state;
                vec![
                    address,
                    Line::of(&r.container),
                    Line::new()
                        .span(mark.tone, mark.glyph)
                        .text(format!(" {word}")),
                    Line::new().dim(r.on_connect),
                ]
            })
            .collect();
        let gives = [
            Give::Drop(""),
            Give::Cut("CONTAINER", 16),
            Give::Cut("ADDRESS", 30),
        ];
        format!(
            "{}\n",
            table::draw(&["ADDRESS", "CONTAINER", "STATE", ""], &rows, p, &gives)
        )
    }
    fn notes(&self, p: Paint) -> String {
        let mut out: String = self
            .refused
            .iter()
            .map(|r| format!("{} {r}\n", p.warn("!")))
            .collect();
        if self.unfronted {
            out.push_str(&format!("{} {}\n", p.warn("!"), names::NO_FRONT_DOOR));
        }
        if !self.rows.is_empty() {
            let open = self.inv.cmd("open <container>");
            out.push_str(&format!("\n  {} {}\n", p.dim("open one:"), p.cmd(&open)));
        }
        out
    }
    fn doc(&self) -> Value {
        list(
            self.rows
                .iter()
                .map(|r| {
                    object(json!({
                        "kind": "ContainerName",
                        "address": r.address,
                        "web": r.web,
                        "container": r.container,
                        "state": r.state.0,
                    }))
                })
                .collect(),
        )
    }
}

pub(crate) fn run(x: &mut Run<'_, '_>) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let all = super::told(x, conn.containers()?);
    let fronted = super::open::front_door_held(x);
    let rows = names::listing(&all, fronted);
    Ok(Done::ok(Names {
        unfronted: !fronted && rows.iter().any(|r| r.web),
        rows,
        refused: all.iter().flat_map(names::refused).collect(),
        inv: *x.inv,
    }))
}
