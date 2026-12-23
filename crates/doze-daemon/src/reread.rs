//! `reread`: doze.hcl read again for what a running stack takes without a restart. The daemon reads the file once, when
//! it starts, and anything that changes what runs still takes a restart (`doze up` does it). A block's `url` changes
//! nothing that runs: it only says how a client reaches the instance. So an edit to it alone is read here, and every
//! reader (the app, `status`, `url`, `env`, `connect`, the outputs) says it from then on, while the database behind it
//! and its connections stay as they are.
//!
//! What is compared is the record of the blocks this daemon started with (`run/blocks.json`), so a file that changed in
//! any other way is refused and nothing is taken from it. A block that refers to the `url` (`container.db.url` in an
//! app's `env`) has changed itself: that app has to start again to be given it.
//!
//! One thing follows a `url` besides words: whether the front door routes the instance's name as http. That stays as it
//! was until the next start: its listener is not closed and opened again, which could move it to another port. The view
//! is right either way (Open asks the names registry which names are routed).

use crate::live::Live;
use crate::{Daemon, Reread, ctl, entry};
use doze_config::{BlockPrint, Config, Instance};
use doze_control::{OutputView, Response, Timestamp};
use std::collections::BTreeMap;
use std::time::SystemTime;

impl Daemon {
    /// The config's outputs, as the file last read has them.
    pub(crate) fn outputs(&self) -> Vec<OutputView> {
        match crate::read(&self.inner.reread).as_ref() {
            Some(r) => r.outputs.clone(),
            None => self.inner.info.outputs.clone(),
        }
    }

    /// When doze.hcl was last read again without a restart; zero when it has not been.
    pub(crate) fn reread_at(&self) -> Timestamp {
        crate::read(&self.inner.reread)
            .as_ref()
            .map_or_else(Timestamp::zero, |r| Timestamp::from_system_time(r.at))
    }
}

/// doze.hcl as it is now, when only `url`s differ from what this daemon runs.
struct Read {
    at: SystemTime,
    /// Its shape, whose prints are the new record.
    shape: Config,
    /// The instances whose `url` differs.
    changed: Vec<Instance>,
    outputs: Vec<OutputView>,
}

/// The `reread` op.
pub(crate) async fn reread(d: &Daemon) -> Response {
    match taken(d).await {
        Ok(()) => Response {
            ok: true,
            reread: d.reread_at(),
            ..Response::default()
        },
        Err(error) => Response {
            error,
            ..Response::default()
        },
    }
}

async fn taken(d: &Daemon) -> Result<(), String> {
    if d.inner.live.is_none() {
        return Err("this daemon cannot read doze.hcl again".into());
    }
    let owned = d.clone();
    let read = d
        .heavy(move || {
            let live = owned.inner.live.as_ref().ok_or_else(String::new)?;
            read_again(live, &run_dir(&owned))
        })
        .await??;
    let mut held = Vec::new();
    for i in &read.changed {
        held.push(d.claim(&i.name)?);
    }
    for i in &read.changed {
        say_again(d, i)?;
    }
    *crate::write(&d.inner.reread) = Some(Reread {
        at: read.at,
        outputs: read.outputs,
    });
    // Last: until everything is said, the record still differs from the file, and the next `up` sees it.
    ctl::write_blocks(&run_dir(d), &read.shape)
        .map_err(|e| format!("recording the blocks: {e}"))?;
    d.engine().nudge();
    Ok(())
}

fn run_dir(d: &Daemon) -> ctl::RunDir {
    ctl::RunDir::of(&d.engine().stack().data_dir)
}

/// Reads the file (blocking: the second read asks the modules, for outputs that show what they publish). The shape
/// first: an edit saved between the two reads then differs from the record made of the first, and is seen next time.
fn read_again(live: &Live, run: &ctl::RunDir) -> Result<Read, String> {
    let at = SystemTime::now();
    let (path, version) = (live.config(), live.version());
    let shape = entry::with_options(version, &doze_config::NoModules, live.env().clone(), |o| {
        doze_config::load_shape(path, o)
    })?;
    let then =
        ctl::blocks(run).ok_or("there is no record of the blocks this daemon started with")?;
    let names = only_urls(&then, &shape.block_fingerprints())?;
    let cfg = entry::load(path, version, live.catalog(), live.env().clone())?;
    Ok(Read {
        at,
        changed: names
            .iter()
            .filter_map(|n| cfg.instance(n).cloned())
            .collect(),
        outputs: entry::outputs_of(&cfg),
        shape,
    })
}

/// The blocks whose `url` differs, when nothing else does; what does otherwise.
fn only_urls(
    then: &BTreeMap<String, BlockPrint>,
    now: &BTreeMap<String, BlockPrint>,
) -> Result<Vec<String>, String> {
    let restart = |name: &str| Err(format!("{name} changed in doze.hcl, which takes a restart"));
    if let Some(gone) = then.keys().find(|n| !now.contains_key(*n)) {
        return restart(gone);
    }
    let mut urls = Vec::new();
    for (name, n) in now {
        match then.get(name) {
            Some(t) if t.runs_as(n) => {
                if t.url != n.url {
                    urls.push(name.clone());
                }
            }
            _ => return restart(name),
        }
    }
    Ok(urls)
}

/// Makes `i`'s labels again from the block as it is now, where its listener is.
fn say_again(d: &Daemon, i: &Instance) -> Result<(), String> {
    let Some(live) = d.inner.live.as_ref() else {
        return Ok(());
    };
    let run = d.engine().stack().run_dir();
    let (front, cat) = (live.front(), live.catalog());
    let grant = match &entry::fronted_one(i, cat, false, &run) {
        Some(f) => {
            let zone = front.zone();
            let grant = zone.grant(&zone.plan(std::slice::from_ref(f))?, f, &run);
            Some(entry::at_ports(&grant, &front.ports(&i.name)))
        }
        None => None,
    };
    let mut l = entry::label(i, cat, grant.as_ref());
    crate::live::opened_labels(&mut l, i, grant.as_ref(), live);
    crate::write(&d.inner.labels).insert(i.name.clone(), l);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use doze_config::Kind;

    fn blocks(rows: &[(&str, &str, &str)]) -> BTreeMap<String, BlockPrint> {
        rows.iter()
            .map(|(name, fp, url)| {
                let p = BlockPrint {
                    kind: Kind::Container,
                    ty: String::new(),
                    fingerprint: (*fp).into(),
                    url: (*url).into(),
                };
                ((*name).to_owned(), p)
            })
            .collect()
    }

    /// Every way a block can differ: only a `url`, written, changed or taken out, is taken without a restart.
    #[test]
    fn only_an_edit_to_urls_is_taken() {
        let then = blocks(&[("db", "1", "a"), ("web", "2", "")]);
        let none: &[&str] = &[];
        for (now, want) in [
            (blocks(&[("db", "1", "a"), ("web", "2", "")]), Ok(none)),
            (
                blocks(&[("db", "1", "b"), ("web", "2", "")]),
                Ok(&["db"][..]),
            ),
            (
                blocks(&[("db", "1", ""), ("web", "2", "c")]),
                Ok(&["db", "web"][..]),
            ),
            (blocks(&[("db", "9", "b"), ("web", "2", "")]), Err("db")),
            (blocks(&[("db", "1", "b")]), Err("web")),
            (
                blocks(&[("db", "1", "b"), ("new", "3", ""), ("web", "2", "")]),
                Err("new"),
            ),
        ] {
            match (only_urls(&then, &now), want) {
                (Ok(got), Ok(want)) => assert_eq!(got, want),
                (Err(got), Err(name)) => assert!(got.starts_with(name), "{got}"),
                (got, want) => assert_eq!(got.is_ok(), want.is_ok(), "{now:?}"),
            }
        }
    }
}
