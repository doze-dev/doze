//! The project's `.env`, which `env()` reads for a variable the environment does not set
//! (docs/port/core/behaviours/dotenv.md, D20 to D25). It is here, in the loader, so that whoever loads a stack sees the
//! same values. Nothing else is taken from the file: no app is given it (`env_file` does that).

use crate::files::io_text;
use crate::host::Host;
use crate::inputs::Inputs;
use doze_hcl::funcs::{EnvFallback, EnvLookup};
use doze_hcl::value::quote::go_quote;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// The file's name, beside doze.hcl.
pub const NAME: &str = ".env";

/// The `.env` of one load: read when a variable is first looked for in it, once.
pub(crate) struct DotEnv {
    path: PathBuf,
    /// What the environment itself sets.
    outer: EnvLookup,
    read: OnceLock<Result<Option<BTreeMap<String, String>>, String>>,
    /// The variables asked for with no default that are set nowhere.
    unset: Mutex<BTreeSet<String>>,
    /// The print of each that was asked for.
    asked: Mutex<Inputs>,
}

impl std::fmt::Debug for DotEnv {
    /// Its path only: the values may be secrets.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DotEnv")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl DotEnv {
    /// The one in `dir`, the config's folder.
    pub(crate) fn beside(host: &dyn Host, dir: &str) -> Arc<DotEnv> {
        Arc::new(DotEnv {
            path: host.abs(&Path::new(dir).join(NAME)),
            outer: host.env_lookup(),
            read: OnceLock::new(),
            unset: Mutex::default(),
            asked: Mutex::default(),
        })
    }

    /// What `env()` asks first.
    pub(crate) fn lookup(self: &Arc<DotEnv>) -> EnvLookup {
        let env = Arc::clone(self);
        Arc::new(move |name| {
            let value = (env.outer)(name);
            value.inspect(|v| env.note(name, Some(v)))
        })
    }

    fn note(&self, name: &str, value: Option<&str>) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let (of, print) = crate::inputs::of_env(name, value);
        asked.insert(of, print);
    }

    /// The print of each variable that was asked for.
    pub(crate) fn asked(&self) -> Inputs {
        let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.clone()
    }

    /// What `env()` asks when the environment has no answer.
    pub(crate) fn fallback(self: &Arc<DotEnv>) -> EnvFallback {
        let file = Arc::clone(self);
        Arc::new(move |name, has_default| {
            let value = file.get(name, has_default)?;
            file.note(name, value.as_deref());
            Ok(value)
        })
    }

    fn get(&self, name: &str, has_default: bool) -> Result<Option<String>, String> {
        let vars = self.read.get_or_init(|| read(&self.path)).as_ref();
        let value = vars
            .map_err(Clone::clone)?
            .as_ref()
            .and_then(|vars| vars.get(name).cloned());
        if value.is_none() && !has_default {
            let mut unset = self.unset.lock().unwrap_or_else(PoisonError::into_inner);
            unset.insert(name.to_owned());
        }
        Ok(value)
    }

    /// Whether `env(name)` has a value, from the environment or from the file.
    pub(crate) fn sets(&self, name: &str) -> bool {
        (self.outer)(name).is_some() || matches!(self.get(name, true), Ok(Some(_)))
    }

    /// Somebody has said that `name` is set nowhere, and where: [`DotEnv::warnings`] does not say it again.
    pub(crate) fn said(&self, name: &str) {
        let mut unset = self.unset.lock().unwrap_or_else(PoisonError::into_inner);
        unset.remove(name);
    }

    /// For `doze lint`: what was empty for want of a value, and where doze looked.
    pub(crate) fn warnings(&self) -> Vec<String> {
        let there = matches!(self.read.get(), Some(Ok(Some(_))));
        let file = self.path.display();
        let looked = if there {
            format!("nor in {file}")
        } else {
            format!("and there is no {file}")
        };
        let unset = self.unset.lock().unwrap_or_else(PoisonError::into_inner);
        let one = |name: &String| {
            let q = go_quote(name);
            format!(
                "env({q}) is empty: {name} is not set where doze runs, {looked}; set it, or give it a default, as in env({q}, \"\")"
            )
        };
        unset.iter().map(one).collect()
    }
}

/// What the file sets; `None` when there is none. A folder of that name (a Python environment) is none.
fn read(path: &Path) -> Result<Option<BTreeMap<String, String>>, String> {
    let fail = |why: &str| Err(format!("{} cannot be read: {why}", path.display()));
    let kind = match std::fs::metadata(path) {
        Ok(m) => m.file_type(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return fail(&io_text(&e)),
    };
    if kind.is_dir() {
        return Ok(None);
    }
    if !kind.is_file() {
        // A pipe would hold the load up until somebody writes to it.
        return fail("it is not a regular file");
    }
    match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(text)) => Ok(Some(doze_os::dotenv::parse(&text))),
        Ok(Err(_)) => fail("it is not UTF-8 text"),
        Err(e) => fail(&io_text(&e)),
    }
}
