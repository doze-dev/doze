//! `volume`: the list (`Volume` documents), and what was made, removed or copied.

use crate::out::{Render, doc, list, object};
use crate::paint::Paint;
use crate::table::{self, Give};
use doze_containers_client::control::VolumeView;
use doze_containers_view::Container;
use doze_containers_view::format::bytes;
use doze_containers_view::stock::VolumeRow;
use doze_containers_view::{Line, shelf, volumes};
use serde_json::{Value, json};

/// The list.
pub(crate) struct Listed {
    pub items: Vec<VolumeView>,
    pub containers: Vec<Container>,
}

const TITLES: [&str; 3] = ["VOLUME", "SIZE", "USED BY"];
const GIVES: [Give; 2] = [Give::Cut("USED BY", 24), Give::Cut("VOLUME", 32)];

fn volume_doc(v: &VolumeView, used_by: &[String]) -> Value {
    doc(
        "Volume",
        object(json!({
            "name": v.name,
            "bytes": Some(v.bytes).filter(|n| *n > 0),
            "unnamed": v.anonymous.then_some(true),
            "labels": Some(&v.labels).filter(|l| !l.is_empty()),
            "usedBy": Some(used_by).filter(|u| !u.is_empty()),
        })),
    )
}

impl Render for Listed {
    fn human(&self, p: Paint) -> String {
        if self.items.is_empty() {
            return String::new();
        }
        let row = |v: &VolumeView| {
            let by = shelf::mounted_by(&v.used_by, &self.containers);
            vec![
                Line::of(VolumeRow::of(v).name),
                Line::of(volumes::size(v)),
                match by.is_empty() {
                    true => Line::new().dim(shelf::NOTHING),
                    false => Line::of(by.join(", ")),
                },
            ]
        };
        let rows: Vec<Vec<Line>> = self.items.iter().map(row).collect();
        format!("{}\n", table::draw(&TITLES, &rows, p, &GIVES))
    }

    fn notes(&self, p: Paint) -> String {
        p.block(&[Line::of(volumes::summary(&self.items))])
    }

    /// A volume has no id but its name.
    fn ids(&self) -> Vec<String> {
        self.items.iter().map(|v| v.name.clone()).collect()
    }

    fn doc(&self) -> Value {
        let one = |v: &VolumeView| volume_doc(v, &shelf::mounted_by(&v.used_by, &self.containers));
        list(self.items.iter().map(one).collect())
    }
}

/// `volume create`: the volume, and whether it was there before.
pub(crate) struct Made {
    pub volume: VolumeView,
    pub was_there: bool,
}

impl Render for Made {
    fn human(&self, p: Paint) -> String {
        let said = match self.was_there {
            true => " was there already; nothing changed",
            false => " made, and empty",
        };
        p.block(&[Line::new()
            .good("✓ ")
            .text(self.volume.name.clone())
            .dim(said)])
    }

    fn doc(&self) -> Value {
        volume_doc(&self.volume, &[])
    }
}

/// `volume rm`: those that are gone.
pub(crate) struct Removed(pub Vec<VolumeView>);

impl Render for Removed {
    fn human(&self, p: Paint) -> String {
        let line = |v: &VolumeView| {
            let l = Line::new()
                .dim("· ")
                .text(VolumeRow::of(v).name)
                .dim(" removed");
            match v.bytes {
                0 => l,
                n => l.dim(format!(", {}", bytes(n))),
            }
        };
        p.block(&self.0.iter().map(line).collect::<Vec<_>>())
    }

    fn doc(&self) -> Value {
        let one = |v: &VolumeView| doc("Removed", json!({"name": v.name, "bytes": v.bytes}));
        match self.0.as_slice() {
            [v] => one(v),
            all => list(all.iter().map(one).collect()),
        }
    }
}

/// `volume cp`.
pub(crate) struct Copied {
    pub name: String,
    pub folder: String,
    pub bytes: u64,
    /// What was not copied, and why.
    pub left_out: Vec<(String, &'static str)>,
}

impl Render for Copied {
    fn human(&self, p: Paint) -> String {
        p.block(&[Line::new()
            .good("✓ ")
            .text(self.name.clone())
            .dim(" copied to ")
            .text(self.folder.clone())
            .dim(format!(", {}", bytes(self.bytes)))])
    }

    fn notes(&self, p: Paint) -> String {
        let line = |(what, why): &(String, &str)| {
            Line::new()
                .span(doze_containers_view::Tone::Warn, "! ")
                .text(format!("{what} was left out: {why}"))
        };
        p.block(&self.left_out.iter().map(line).collect::<Vec<_>>())
    }

    fn doc(&self) -> Value {
        let left: Vec<&String> = self.left_out.iter().map(|(what, _)| what).collect();
        doc(
            "VolumeCopy",
            object(json!({
                "name": self.name,
                "folder": self.folder,
                "bytes": self.bytes,
                "leftOut": Some(left).filter(|l| !l.is_empty()),
            })),
        )
    }
}
