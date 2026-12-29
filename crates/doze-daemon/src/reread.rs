//! `reread`: doze.hcl read again for what a running stack takes without a restart. The daemon reads the file once, when
//! it starts, and anything that changes what runs still takes a restart (`doze up` does it). A block's `url` changes
//! nothing that runs: it only says how a client reaches the instance. So an edit to it alone is read here, and every
//! reader (the app, `status`, `url`, `env`, `connect`, the outputs) says it from then on, while the database behind it
//! and its connections stay as they are.
//!
//! What is compared is the record of what this daemon started with: every block's print and every stack-wide setting's
//! (`run/blocks.json`, `run/settings.prints`). They cover everything it runs with but the `url`s
//! (`doze_config::fingerprint`), so a file that changed in any other way is refused and nothing is taken from it: the
//! record then still differs from the file, and the next `up` restarts. What no print covers, because nothing runs with
//! it, is not seen here either: where a block is in the file, and the file's own words that the tooltips quote. A block that refers to the `url` (`container.db.url` in an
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
    if d.inner.host.is_some() {
        return Err("the shared containers are in no file that could be read again".into());
    }
    if d.inner.live.is_none() {
        return Err("this daemon cannot read doze.hcl again".into());
    }
    let owned = d.clone();
    let told = crate::share::AsTold::of(&d.inner.uses);
    let read = d
        .heavy(move || {
            let live = owned.inner.live.as_ref().ok_or_else(String::new)?;
            read_again(live, &run_dir(&owned), &told)
        })
        .await??;
    let mut held = Vec::new();
    for i in &read.changed {
        held.push(d.claim(&i.name, "read again")?);
    }
    for i in &read.changed {
        say_again(d, i)?;
    }
    *crate::write(&d.inner.reread) = Some(Reread {
        at: read.at,
        outputs: read.outputs,
    });
    // Last: until everything is said, the record still differs from the file, and the next `up` sees it.
    ctl::write_record(&run_dir(d), &read.shape)
        .map_err(|e| format!("recording the blocks: {e}"))?;
    d.engine().nudge();
    Ok(())
}

fn run_dir(d: &Daemon) -> ctl::RunDir {
    ctl::RunDir::of(&d.engine().stack().data_dir)
}

/// Reads the file (blocking: the second read asks the modules, for outputs that show what they publish). The shape
/// first: an edit saved between the two reads then differs from the record made of the first, and is seen next time.
/// A shared container is where this daemon was told: nobody is asked again.
fn read_again(live: &Live, run: &ctl::RunDir, told: &crate::share::AsTold) -> Result<Read, String> {
    let at = SystemTime::now();
    let (path, version) = (live.config(), live.version());
    let shape = entry::with_options(version, &doze_config::NoModules, live.env().clone(), |o| {
        doze_config::load_shape(path, o).map(|cfg| doze_config::plain::noted(path, o, cfg))
    })?;
    let no_record = "there is no record of what this daemon started with";
    same_settings(
        &ctl::settings(run).ok_or(no_record)?,
        &shape.setting_prints(),
    )?;
    let then = ctl::blocks(run).ok_or(no_record)?;
    let names = only_urls(&then, &shape.block_fingerprints())?;
    if let Some(inputs) = ctl::inputs(run) {
        same_env_files(&inputs, &shape.inputs)?;
    }
    let cfg = entry::load(path, version, live.catalog(), live.env().clone(), told)?;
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

/// Refuses a file whose stack-wide settings are not the ones recorded.
fn same_settings(
    then: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> Result<(), String> {
    match doze_config::differing(then, now).first() {
        Some(name) => Err(restart(name)),
        None => Ok(()),
    }
}

/// Refuses while a container gets other variables of its `env_file` than it was started with: the record made anew would
/// have them, and nothing would say any more that the container has not.
fn same_env_files(
    then: &doze_config::inputs::Inputs,
    now: &doze_config::inputs::Inputs,
) -> Result<(), String> {
    let edited = doze_config::inputs::Edited::between(then, now);
    match edited.env_files.keys().next() {
        Some(name) => Err(format!(
            "the env_file of {name} changed, which takes a restart"
        )),
        None => Ok(()),
    }
}

/// The refusal for what takes a restart.
fn restart(name: &str) -> String {
    format!("{name} changed in doze.hcl, which takes a restart")
}

/// The blocks whose `url` differs, when nothing else does; what does otherwise.
fn only_urls(
    then: &BTreeMap<String, BlockPrint>,
    now: &BTreeMap<String, BlockPrint>,
) -> Result<Vec<String>, String> {
    if let Some(gone) = then.keys().find(|n| !now.contains_key(*n)) {
        return Err(restart(gone));
    }
    let mut urls = Vec::new();
    for (name, n) in now {
        match then.get(name) {
            Some(t) if t.runs_as(n) => {
                if t.url != n.url {
                    urls.push(name.clone());
                }
            }
            _ => return Err(restart(name)),
        }
    }
    Ok(urls)
}

/// Makes `i`'s labels again from the block as it is now, where its listener is.
fn say_again(d: &Daemon, i: &Instance) -> Result<(), String> {
    let Some(live) = d.inner.live.as_ref() else {
        return Ok(());
    };
    let (run, stack) = (
        d.engine().stack().run_dir(),
        d.engine().stack().name.clone(),
    );
    let (front, cat) = (live.front(), live.catalog());
    if let Some(share) = d.inner.uses.get(&i.name) {
        let mut l = entry::label_of(share, i, cat);
        crate::own_url::from_inside(&mut l, i, &stack);
        crate::write(&d.inner.labels).insert(i.name.clone(), l);
        return Ok(());
    }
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
    crate::own_url::from_inside(&mut l, i, &stack);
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
                    makes: Vec::new(),
                };
                ((*name).to_owned(), p)
            })
            .collect()
    }

    /// Every stack-wide setting, changed or not recorded: refused, by its name.
    #[test]
    fn an_edit_to_a_stack_wide_setting_is_refused() {
        let then = doze_config::Config::default().setting_prints();
        assert_eq!(same_settings(&then, &then), Ok(()));
        for name in then.keys() {
            let mut now = then.clone();
            now.insert(name.clone(), "other".into());
            let why = same_settings(&then, &now).unwrap_err();
            assert!(why.starts_with(name.as_str()), "{why}");
            let mut missing = then.clone();
            missing.remove(name);
            assert!(same_settings(&missing, &then).is_err(), "{name}");
        }
    }

    /// Taken in with a `url`, what the file says now would pass for what the container has.
    #[test]
    fn an_edit_to_an_env_file_is_refused() {
        let read = |print: &str| {
            let of = [
                ("env_file db", doze_config::inputs::READ),
                ("env_file db KEY", print),
            ];
            of.map(|(k, v)| (k.to_owned(), v.to_owned())).into()
        };
        assert_eq!(same_env_files(&read("1"), &read("1")), Ok(()));
        let why = same_env_files(&read("1"), &read("2")).unwrap_err();
        assert_eq!(why, "the env_file of db changed, which takes a restart");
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
