//! What a container's variables were when its volume was first filled. A database image reads its login from them only
//! while its volume is empty; changed later they do nothing, and clients are refused with no word of why. So `doze up`
//! and `doze lint` compare, and say which changed. Which variables an image reads so is the recipe table's to say
//! (doze-detect): this keeps every variable, and knows no image.
//!
//! Each volume the stack makes carries a random id ([`VOLUME_LABEL`]), and the record in the block's state folder names
//! it, so a record never speaks of another volume: one reset, or removed by any other program, has another id or none.
//!
//! | The volume                                | The record                                              |
//! |-------------------------------------------|---------------------------------------------------------|
//! | made now                                  | begun: today's values                                   |
//! | begun, its container made again           | today's values: nothing was ready yet, so nothing kept  |
//! | begun, its container ready                | settled: the values stay as they are                    |
//! | settled                                   | left                                                    |
//! | from before doze kept these               | no values, and nothing is said of them                  |
//!
//! How far its first start came is noted too (`unfinished.rs`): written down, and flushed, before a program
//! can write to it.
//!
//! The record also names the image that last became ready on the volume: what is in it is that program's, whatever doze.hcl
//! says by now. A backup says it of its data. One that started and was never ready is not named.
//!
//! A reset deletes the folder, and the record with it. One that is finished while the stack has another name
//! (`crate::wipe::UnderOldName`) leaves the record: it speaks of the volumes under that name too.
//!
//! No value is kept, only its hash with the volume's id, in a file only its owner reads. A hash is no secret's
//! equal, but a short password can be guessed from one: it is no more open than doze.hcl beside it.

use super::Want;
use super::unfinished::{Came, Cut, Keeps, Mark, SHUT};
use doze_order::Keyed;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The record's file, in the block's state folder.
pub(crate) const FILE: &str = "first-start.json";

/// Whether the file `name` in a block's state folder is what doze notes there of its volumes: no one's data.
pub(crate) fn is_note(name: &std::ffi::OsStr) -> bool {
    doze_projects::moved::NOTES.iter().any(|n| name == *n)
}

/// The label with a volume's id.
pub const VOLUME_LABEL: &str = "dev.doze.volume";

/// One volume's record.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Filled {
    id: String,
    /// The id its values were hashed with, when that is another: of the volume this one was restored from.
    salt: String,
    settled: bool,
    /// How far its first start came; nothing is meant by it once it is settled.
    came: Came,
    /// What the image does with it, as it was asked before its first start; nothing is meant by it once it is settled.
    keeps: Keeps,
    /// As [`Mark::run`], [`Mark::missed`] and [`Mark::opened`]; nothing is meant by them once it is settled.
    run: String,
    missed: String,
    opened: Vec<u16>,
    /// As [`Mark::exposes`].
    exposes: Vec<u16>,
    /// As [`Mark::another`].
    another: bool,
    /// Each variable's hash; `None`: it was filled before doze kept these.
    values: Option<BTreeMap<String, String>>,
    /// The image that last became ready on it, and its digest; empty: not known.
    image: String,
    digest: String,
}

/// What a container that is ready runs, and the id of each of its volumes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Ran {
    pub(super) image: String,
    pub(super) digest: String,
    pub(super) volumes: BTreeMap<String, String>,
    /// Which run of the container it is ([`super::engine::run_of`]).
    pub(super) run: String,
}

/// Those of `volumes` in `all` that a first start has begun on.
fn begun<'a>(all: &'a mut Record, volumes: &'a [String]) -> impl Iterator<Item = &'a mut Filled> {
    let its = all.iter_mut().filter(|(name, _)| volumes.contains(name));
    its.map(|(_, f)| f)
        .filter(|f| !f.settled && f.came == Came::Begun)
}

impl Filled {
    fn is_settled(&mut self) {
        self.settled = true;
        self.came = Came::default();
        self.run.clear();
        self.missed.clear();
        self.opened.clear();
        self.exposes.clear();
        self.another = false;
    }

    fn json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({"id": self.id, "settled": self.settled});
        let Some(all) = v.as_object_mut() else {
            return v;
        };
        if let Some(came) = self.came.json().filter(|_| !self.settled) {
            all.insert("first".into(), came);
            all.insert("keeps".into(), serde_json::json!(self.keeps));
        }
        if let Some(values) = &self.values {
            all.insert("values".into(), serde_json::json!(values));
        }
        if !self.opened.is_empty() {
            all.insert("opened".into(), serde_json::json!(self.opened));
        }
        if !self.exposes.is_empty() {
            all.insert("exposes".into(), serde_json::json!(self.exposes));
        }
        if self.another {
            all.insert("another".into(), true.into());
        }
        for (key, said) in [
            ("salt", &self.salt),
            ("run", &self.run),
            ("missed", &self.missed),
            ("image", &self.image),
            ("digest", &self.digest),
        ] {
            if !said.is_empty() {
                all.insert(key.into(), said.clone().into());
            }
        }
        v
    }

    fn read(f: &serde_json::Value) -> Option<Filled> {
        let said = |key: &str| f.get(key).and_then(|s| s.as_str()).unwrap_or_default();
        let ports = |key: &str| {
            let all = f.get(key).cloned();
            all.and_then(|all| serde_json::from_value(all).ok())
                .unwrap_or_default()
        };
        let one = |(k, h): (&String, &serde_json::Value)| Some((k.clone(), h.as_str()?.to_owned()));
        let values = match f.get("values") {
            Some(all) => Some(all.as_object()?.iter().filter_map(one).keyed()),
            None => None,
        };
        Some(Filled {
            salt: said("salt").to_owned(),
            run: said("run").to_owned(),
            missed: said("missed").to_owned(),
            opened: ports("opened"),
            exposes: ports("exposes"),
            another: f.get("another").and_then(|a| a.as_bool()) == Some(true),
            image: said("image").to_owned(),
            digest: said("digest").to_owned(),
            id: f.get("id")?.as_str()?.to_owned(),
            settled: f.get("settled")?.as_bool()?,
            came: Came::read(f.get("first")),
            keeps: f
                .get("keeps")
                .and_then(|keeps| serde_json::from_value(keeps.clone()).ok())
                .unwrap_or_default(),
            values,
        })
    }
}

type Record = BTreeMap<String, Filled>;

/// The record of one container's volumes.
#[derive(Debug, Clone)]
pub struct FirstStart(PathBuf);

#[cfg_attr(not(unix), allow(dead_code))]
impl FirstStart {
    /// The block's state folder.
    pub(super) fn folder(&self) -> &Path {
        self.0.parent().unwrap_or(Path::new("."))
    }

    /// The record in the block's state folder.
    pub fn of(cfg: &doze_config::Config, block: &str) -> FirstStart {
        FirstStart(Path::new(&cfg.cluster_dir(block)).join(FILE))
    }

    /// The record in the state folder `folder` of a block.
    #[must_use]
    pub fn in_folder(folder: &Path) -> FirstStart {
        FirstStart(folder.join(FILE))
    }

    /// What it says of `volumes`, each with the name it has in a copy, to go with the copy.
    #[must_use]
    pub fn of_copies(&self, volumes: &[(&str, &str)]) -> serde_json::Value {
        let all = self.read();
        let of =
            |(copy, volume): &(&str, &str)| Some(((*copy).to_owned(), all.get(*volume)?.json()));
        let mut said = serde_json::Map::new();
        said.extend(volumes.iter().filter_map(of));
        if said.is_empty() {
            return serde_json::Value::Null;
        }
        said.into()
    }

    /// `volumes` hold what `copies` ([`FirstStart::of_copies`]) speaks of now: each with its name in the copy, its own
    /// and its new id.
    ///
    /// # Errors
    /// It cannot be written.
    pub fn restored(
        &self,
        volumes: &[(&str, &str, &str)],
        copies: &serde_json::Value,
    ) -> Result<(), String> {
        self.change(|all| {
            for (copy, volume, id) in volumes {
                all.remove(*volume);
                if let Some(mut f) = copies.get(*copy).and_then(Filled::read) {
                    let was = std::mem::replace(&mut f.id, (*id).to_owned());
                    if f.salt.is_empty() {
                        f.salt = was;
                    }
                    f.came = f.came.restored(f.keeps, &f.missed);
                    f.opened.clear();
                    all.insert((*volume).to_owned(), f);
                }
            }
        })
    }

    /// The container is made from `want`; `made` are the volumes made for it just now, with their ids.
    pub(super) fn begin(&self, want: &Want, made: &BTreeMap<String, String>) -> Result<(), String> {
        self.change(|all| {
            for (name, id) in made {
                let filled = Filled {
                    id: id.clone(),
                    came: Came::New,
                    ..Filled::default()
                };
                all.insert(name.clone(), filled);
            }
            for f in all.values_mut().filter(|f| !f.settled) {
                f.salt.clear();
                f.values = Some(hashed(&f.id, want));
            }
        })
    }

    /// The unnamed volumes `names` were made for a container that has not started: each is new, unless it is noted.
    pub(super) fn unnamed(&self, names: &[String]) -> Result<(), String> {
        if names.is_empty() {
            return Ok(());
        }
        self.change(|all| {
            for name in names {
                // It has no word of doze's on it, and its name is one nobody else has.
                all.entry(name.clone()).or_insert_with(|| Filled {
                    id: name.clone(),
                    came: Came::New,
                    ..Filled::default()
                });
            }
        })
    }

    /// How far the first start of each of `volumes` came, as far as it is noted. A record that does not read says nothing of
    /// them: that is no reason to refuse data.
    pub(super) fn marks(&self, volumes: &[String]) -> Vec<Mark> {
        let all = self.read();
        let of = |n: &String| {
            all.get(n).map(|f| Mark {
                volume: n.clone(),
                id: f.id.clone(),
                settled: f.settled,
                came: f.came.clone(),
                keeps: f.keeps,
                run: f.run.clone(),
                missed: f.missed.clone(),
                opened: f.opened.clone(),
                exposes: f.exposes.clone(),
                another: f.another,
            })
        };
        volumes.iter().filter_map(of).collect()
    }

    /// A record that does not read is put aside, and said: the next one is begun.
    pub(super) fn mend(&self) {
        if self.known().is_err()
            && let Err(why) = self.change(|_| {})
        {
            crate::say::say(format_args!("{why}"));
        }
    }

    /// The first start that has begun on `volumes` is the run `run` of the container.
    pub(super) fn runs_as(&self, volumes: &[String], run: &str) -> Result<(), String> {
        self.change(|all| {
            for f in begun(all, volumes).filter(|f| f.run.is_empty()) {
                run.clone_into(&mut f.run);
            }
        })
    }

    /// doze may miss, for `why`, that the first start on `volumes` is finished. What was seen first stays.
    pub(super) fn missed(&self, volumes: &[String], why: &str) -> Result<(), String> {
        self.change(|all| {
            for f in begun(all, volumes).filter(|f| f.missed.is_empty()) {
                why.clone_into(&mut f.missed);
            }
        })
    }

    /// The run `run` of the first start on `volumes` was seen to listen on `ports` for others; `passed`: its check had passed
    /// too, so whatever was missed before, only its own port is missing now.
    pub(super) fn opened(
        &self,
        volumes: &[String],
        run: &str,
        (ports, passed): (&[u16], bool),
    ) -> Result<(), String> {
        self.change(|all| {
            for f in begun(all, volumes).filter(|f| !run.is_empty() && f.run == run) {
                f.opened = ports.to_vec();
                if passed {
                    SHUT.clone_into(&mut f.missed);
                }
            }
        })
    }

    /// The first start that was the run `run` was finished, as is known since: also of one that was refused meanwhile.
    pub(super) fn was_whole(&self, volumes: &[String], run: &str) -> Result<(), String> {
        self.change(|all| {
            let its = all.iter_mut().filter(|(name, _)| volumes.contains(name));
            for f in its.map(|(_, f)| f).filter(|f| !f.settled && f.run == run) {
                f.is_settled();
            }
        })
    }

    /// A client of `volumes` was answered at doze's own address by the run `run`: a person's data may be in them from here
    /// on. Which image is good for them is not said by that.
    pub(super) fn used(&self, volumes: &[String], run: &str) -> Result<(), String> {
        self.change(|all| {
            for f in begun(all, volumes).filter(|f| !run.is_empty() && f.run == run) {
                f.is_settled();
            }
        })
    }

    /// doze stopped the first start on `volumes` for a moment, to copy what may be whole, and starts it again: that run is
    /// the one that can finish it now.
    pub(super) fn goes_on(&self, volumes: &[String]) -> Result<(), String> {
        self.change(|all| {
            let its = all.iter_mut().filter(|(name, _)| volumes.contains(name));
            for f in its.map(|(_, f)| f).filter(|f| !f.settled) {
                if matches!(&f.came, Came::Half(cut) if cut.whole) {
                    f.came = Came::Begun;
                }
                if f.came == Came::Begun {
                    f.run.clear();
                }
            }
        })
    }

    /// Each of `volumes` whose first start is not finished is `to(what it was)` from here on. It is on the disk once this
    /// answers.
    pub(super) fn came(&self, volumes: &[String], to: impl Fn(Came) -> Came) -> Result<(), String> {
        self.change(|all| {
            for name in volumes {
                if let Some(f) = all.get_mut(name).filter(|f| !f.settled) {
                    f.came = to(std::mem::take(&mut f.came));
                }
            }
        })
    }

    /// Each of `volumes` was looked into, once the program that began on it had ended ([`Came::looked`]).
    pub(super) fn looked(
        &self,
        volumes: &[String],
        written: bool,
        cut: &Cut,
    ) -> Result<(), String> {
        self.change(|all| {
            for name in volumes {
                if let Some(f) = all.get_mut(name).filter(|f| !f.settled) {
                    f.came = std::mem::take(&mut f.came).looked(f.keeps, written, cut);
                }
            }
        })
    }

    /// A program is about to be started on `volumes`; `keeps`: what its image does with each; `exposes`: on which ports it
    /// serves, and whether the block runs `another` program, where the image was asked now. It is on the disk once this answers.
    pub(super) fn begins(
        &self,
        volumes: &[String],
        keeps: &BTreeMap<String, Keeps>,
        (exposes, another): (&[u16], bool),
    ) -> Result<(), String> {
        self.change(|all| {
            for name in volumes {
                let Some(f) = all.get_mut(name).filter(|f| !f.settled) else {
                    continue;
                };
                if f.came == Came::New {
                    f.run.clear();
                    f.missed.clear();
                    f.opened.clear();
                }
                f.came = std::mem::take(&mut f.came).begins();
                if let Some(now) = keeps.get(name) {
                    f.keeps = *now;
                    f.exposes = exposes.to_vec();
                    f.another = another;
                }
            }
        })
    }

    /// The container is ready: what its volumes hold was made with the values recorded, and is what `ran` writes; `None`:
    /// the engine does not say which that is. One that is known to be half made stays so: a program that starts on it makes
    /// it no more whole. So does one that another run began on than the one that is ready: `docker start` on what was cut
    /// off is ready at once. `here`: this daemon began the first start just now, and waited for it.
    pub(super) fn settle(&self, want: &Want, ran: Option<&Ran>, here: bool) -> Result<(), String> {
        let began = |f: &Filled| here || ran.is_some_and(|r| !r.run.is_empty() && f.run == r.run);
        super::last::ran(self.folder(), want);
        self.change(|all| {
            for f in all.values_mut().filter(|f| !f.came.is_half()) {
                if f.came != Came::Begun || f.keeps != Keeps::SetsUp || began(f) {
                    f.is_settled();
                }
            }
            written_by(all, want, ran);
        })
    }

    /// The image that was last ready on those of its volumes that are `volumes`: it may have had others before. `None`: which
    /// they are is not known here, so all that are noted have to agree.
    pub(super) fn image(&self, volumes: Option<&[String]>) -> Option<String> {
        let mut its = self.read();
        its.retain(|name, f| {
            let on_it = volumes.is_none_or(|all| all.contains(name));
            on_it && f.settled && !f.image.is_empty()
        });
        let mut images = its.into_values().map(|f| f.image);
        let first = images.next()?;
        (volumes.is_some() || images.all(|i| i == first)).then_some(first)
    }

    /// Of the volumes `names` of `want`, which are not there, those that a container was ready on: they held data.
    ///
    /// # Errors
    /// The record does not read: any of them may have.
    pub(super) fn held<'a>(
        &self,
        want: &Want,
        names: impl Iterator<Item = &'a String>,
    ) -> Result<Vec<String>, String> {
        let names: Vec<String> = names.cloned().collect();
        if names.is_empty() {
            return Ok(names);
        }
        let all = self.known().map_err(|why| {
            let (file, block) = (self.0.display(), &want.block);
            let missing = names.join(", ");
            format!(
                "{file} does not read ({why}). It says which volumes held data of {block}, and {missing} is not in the containers engine: doze does not know whether it did. Nothing was started. If {block} had no data, or may start empty, delete that file and start again; else put the volume back first (the engine's data may have been moved or restored, or `doze restore` has a backup)"
            )
        })?;
        let held = |n: &String| {
            let f = all.get(n);
            f.is_some_and(|f| f.settled || f.came == Came::AsItIs)
        };
        Ok(names.into_iter().filter(held).collect())
    }

    /// Nothing is known of the volumes `names` any more.
    pub(super) fn forget<'a>(
        &self,
        names: impl IntoIterator<Item = &'a String>,
    ) -> Result<(), String> {
        self.change(|all| {
            for name in names {
                all.remove(name);
            }
        })
    }

    /// The image that what is in all of `volumes` (each with its id) was last ready for, and its digest; `None`: it is not
    /// known, or not one.
    #[must_use]
    pub fn written_by(&self, volumes: &[(&str, &str)]) -> Option<(String, String)> {
        let all = self.read();
        let of = |(name, id): &(&str, &str)| {
            let f = all
                .get(*name)
                .filter(|f| f.id == *id && !f.image.is_empty())?;
            Some((f.image.clone(), f.digest.clone()))
        };
        let mut each = volumes.iter().map(of);
        let first = each.next()??;
        each.all(|o| o.as_ref() == Some(&first)).then_some(first)
    }

    /// Of `names`, those whose value is not the one `volume` was filled with, and the volume's id. `None` when all
    /// are, or when nothing is known.
    fn changed(&self, want: &Want, volume: &str, names: &[&str]) -> Option<(String, Vec<String>)> {
        let filled = self.read().remove(volume).filter(|f| f.settled)?;
        let values = filled.values?;
        let with = if filled.salt.is_empty() {
            &filled.id
        } else {
            &filled.salt
        };
        let now = hashed(with, want);
        let changed: Vec<String> = names
            .iter()
            .filter(|n| now.get(**n) != values.get(**n))
            .map(|n| (*n).to_owned())
            .collect();
        (!changed.is_empty()).then_some((filled.id, changed))
    }

    /// For what only adds a warning: one that does not read is none.
    fn read(&self) -> Record {
        self.known().unwrap_or_default()
    }

    /// What it says; empty when there is none.
    ///
    /// # Errors
    /// It is there and does not read, whole.
    fn known(&self) -> Result<Record, String> {
        let text = match std::fs::read(&self.0) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Record::new()),
            text => text.map_err(|e| e.to_string())?,
        };
        let v: serde_json::Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
        let each = v.as_object().ok_or("it is no list of volumes")?.iter();
        let one = |(k, f): (&String, _)| {
            let filled = Filled::read(f).ok_or_else(|| format!("what it says of {k}"))?;
            Ok::<_, String>((k.clone(), filled))
        };
        Ok(each
            .map(one)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .keyed())
    }

    /// Reads it, changes it and writes it, with nobody else of this program doing so meanwhile.
    fn change(&self, to: impl FnOnce(&mut Record)) -> Result<(), String> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = crate::lock(&ONE);
        let mut all = self.to_change()?;
        let before = all.clone();
        to(&mut all);
        self.write(&before, &all)
    }

    /// What it says, to be written again; one that does not read is kept beside, for a person.
    fn to_change(&self) -> Result<Record, String> {
        self.known().or_else(|_| {
            super::kept::set_aside(&self.0)?;
            Ok(Record::new())
        })
    }

    /// Written beside and renamed into place, readable by its owner only.
    fn write(&self, before: &Record, all: &Record) -> Result<(), String> {
        if before == all {
            return Ok(());
        }
        let mut json = serde_json::Map::new();
        json.extend(all.iter().map(|(k, f)| (k.clone(), f.json())));
        let put = || -> std::io::Result<()> {
            if let Some(dir) = self.0.parent() {
                doze_os::fs::create_private(dir)?;
            }
            let text = serde_json::Value::Object(json).to_string();
            doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &self.0, text.as_bytes())
        };
        put().map_err(|e| format!("noting what its volume is filled with: {e}"))
    }
}

/// Notes in `all` that what the volumes of `want` hold is what `ran` writes.
fn written_by(all: &mut Record, want: &Want, ran: Option<&Ran>) {
    for name in &want.volumes {
        let Some((id, ran)) = ran.and_then(|r| Some((r.volumes.get(name)?, r))) else {
            if let Some(f) = all.get_mut(name) {
                f.image.clear();
                f.digest.clear();
            }
            continue;
        };
        let f = all.entry(name.clone()).or_default();
        if f.id != *id {
            // What was noted is of another one.
            *f = Filled {
                id: id.clone(),
                settled: true,
                ..Filled::default()
            };
        }
        if !f.settled {
            continue;
        }
        f.image.clone_from(&ran.image);
        f.digest.clone_from(&ran.digest);
    }
}

/// Each variable of `want` with its hash for the volume `id`. The name is hashed too, so two that are equal do not
/// look it.
fn hashed(id: &str, want: &Want) -> BTreeMap<String, String> {
    want.request
        .env
        .iter()
        .filter_map(|e| e.split_once('='))
        .map(|(k, v)| {
            let hash = Sha256::digest(format!("{id}\0{k}\0{v}"));
            (k.to_owned(), hex::encode(hash))
        })
        .keyed()
}

/// A new volume's id.
///
/// # Errors
/// The system gives no random bytes.
pub fn new_id() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| format!("a volume's id: {e}"))?;
    Ok(hex::encode(b))
}

/// Of the variables `names`, those that no longer have the value the volume at `path` in container `block` was filled
/// with. Empty when none has changed and when it cannot be known: nothing was recorded, the containers engine does not
/// answer, or the volume is another one now. Also empty for a block that reads a module, whose values a config read
/// without its modules (as `up` and `lint` read it) does not have. Starts nothing.
pub fn changed(cfg: &doze_config::Config, block: &str, path: &str, names: &[&str]) -> Vec<String> {
    let Some(i) = cfg.instance(block) else {
        return Vec::new();
    };
    let module = |r: &doze_config::model::Ref| {
        let of = cfg.instance(&r.name);
        of.is_none_or(|t| t.kind() == doze_config::Kind::Module)
    };
    let (Some(c), false) = (i.container(), i.refs.iter().any(module)) else {
        return Vec::new();
    };
    let want = Want::new(cfg, i, c);
    // What it would get is not known, and it is not started.
    if want.env_unread.is_some() {
        return Vec::new();
    }
    let at = |v: &doze_config::model::Volume| Path::new(path).starts_with(&v.path);
    // The volumes of `want` are the block's, in its order.
    let volume = c.volumes.iter().zip(&want.volumes).find(|(v, _)| at(v));
    let Some((_, volume)) = volume else {
        return Vec::new();
    };
    let Some((id, changed)) = FirstStart::of(cfg, block).changed(&want, volume, names) else {
        return Vec::new();
    };
    let socket = super::engine_socket(Path::new(&cfg.home));
    if super::engine::volume_id(&socket, volume).as_ref() == Some(&id) {
        changed
    } else {
        Vec::new()
    }
}

#[cfg(all(test, unix))]
#[path = "first_start_tests.rs"]
mod tests;
