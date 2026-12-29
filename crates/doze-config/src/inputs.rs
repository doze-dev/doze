//! What a load was made of: the files' text, the value of each variable it asked for and what each container gets of its
//! `env_file`, as prints. The prints of what came out of it (`crate::fingerprint`) hold good within one build of doze alone. These are of what people edit, and every
//! build makes them alike, so they tell an edit from another reading of the same file, and a variable from the file.

use crate::files::Files;
use crate::model::{Instance, Spec};
use doze_order::Keyed;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

/// By what each is of: `FILES`, `env NAME`, `var NAME`, and of a container with an `env_file` both `env_file BLOCK` and, for
/// each variable it gets of it, `env_file BLOCK NAME`.
pub type Inputs = BTreeMap<String, String>;

/// The text of all files.
const FILES: &str = "files";
const ENV: &str = "env ";
const VAR: &str = "var ";
const ENV_FILE: &str = "env_file ";

/// Long enough to see that it is another one. It does not hide a value that can be guessed: who has the print can try each
/// guess, and a short one only makes a wrong guess likelier to pass. So the file with them is its owner's alone.
fn print_of(text: &str) -> String {
    let mut print = hex::encode(Sha256::digest(text));
    print.truncate(8);
    print
}

pub(crate) fn of_files(files: &Files) -> (String, String) {
    let all = files.files.iter();
    let all = all.map(|f| print_of(f.src.text()));
    (FILES.to_owned(), print_of(&all.collect::<String>()))
}

/// The variable `name` of the environment or of `.env`; `None`: it is set nowhere.
pub(crate) fn of_env(name: &str, value: Option<&str>) -> (String, String) {
    let print = value.map_or_else(|| "unset".to_owned(), |v| print_of(&format!("{name}={v}")));
    (format!("{ENV}{name}"), print)
}

/// The value of `variable "name"`, wherever it came from.
pub(crate) fn of_var(name: &str, value: &doze_hcl::Value) -> (String, String) {
    (format!("{VAR}{name}"), print_of(&format!("{value:?}")))
}

/// What the container `i` gets of its `env_file`, which is read when it is made and so belongs to what a daemon started with;
/// `None`: it is no container, or has no such file. An app's is not here: a save of it starts the app again
/// (`doze_engine`'s `env_file`).
pub(crate) fn of_env_file(i: &Instance) -> Option<Inputs> {
    let mut vars = doze_engine::process::parse_env_file(Path::new(i.container_env_file()?));
    // The block's own `env` goes before the file.
    match &i.spec {
        Spec::Shared(s) => vars.retain(|name, value| s.settings.env().get(name) == Some(value)),
        _ => vars.retain(|name, _| i.container().is_none_or(|c| !c.env.contains_key(name))),
    }
    let block = &i.name;
    let one = |(name, value): (&String, &String)| {
        let of = format!("{ENV_FILE}{block} {name}");
        (of, print_of(&format!("{name}={value}")))
    };
    let mut all: Inputs = vars.iter().map(one).keyed();
    all.insert(format!("{ENV_FILE}{block}"), "read".to_owned());
    Some(all)
}

/// The names of the variables that each container gets otherwise of its `env_file`, by the container. Only of those that
/// have one in both: where the line is new or gone, doze.hcl was edited; and an older doze noted none.
fn env_files(then: &Inputs, now: &Inputs) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let differ = crate::fingerprint::differing(then, now);
    for of in differ.iter().filter_map(|k| k.strip_prefix(ENV_FILE)) {
        let Some((block, name)) = of.split_once(' ') else {
            continue;
        };
        let read = format!("{ENV_FILE}{block}");
        if then.contains_key(&read) && now.contains_key(&read) {
            let names = out.entry(block.to_owned()).or_default();
            names.push(name.to_owned());
        }
    }
    out
}

/// What of two loads differs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edited {
    /// The files' text.
    pub files: bool,
    /// The variables that have another value, by name.
    pub variables: Vec<String>,
    /// The variables that a container gets otherwise of its `env_file`, by the container's name.
    pub env_files: BTreeMap<String, Vec<String>>,
}

impl Edited {
    #[must_use]
    pub fn between(then: &Inputs, now: &Inputs) -> Edited {
        let files = then.get(FILES) != now.get(FILES);
        // One that is asked for in one of them only was put in the file, or taken out.
        let other = now
            .iter()
            .filter(|(k, v)| then.get(*k).is_some_and(|t| t != *v));
        let name = |(k, _): (&String, &String)| {
            // What `variable` says is in the file.
            let var = k.strip_prefix(VAR).filter(|_| !files);
            k.strip_prefix(ENV).or(var).map(str::to_owned)
        };
        Edited {
            files,
            env_files: env_files(then, now),
            variables: other.filter_map(name).collect(),
        }
    }

    /// Nothing that a person can change.
    #[must_use]
    pub fn is_none(&self) -> bool {
        !self.files && self.variables.is_empty() && self.env_files.is_empty()
    }
}
