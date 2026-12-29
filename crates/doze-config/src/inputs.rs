//! What a load was made of: the files' text, the value of each variable it asked for and what each container gets of its
//! `env_file`, as prints. The prints of what came out of it (`crate::fingerprint`) hold good within one build of doze alone. These are of what people edit, and every
//! build makes them alike, so they tell an edit from another reading of the same file, and a variable from the file.

use crate::files::Files;
use crate::model::{Instance, Spec};
use doze_order::Keyed;
use doze_os::dotenv::may_be_said;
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
/// In the place of a variable's name: all lines of the `env_file` together whose text may be part of a secret
/// ([`may_be_said`]). No variable can be called so.
pub const NO_NAMES: &str = "=";
/// Under `env_file BLOCK`: it was read, and which names are written down was decided by [`may_be_said`] as it is now. When
/// that gets stricter, this is another one: what an older doze wrote down as a name is then not said.
pub const READ: &str = "read-2";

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

/// The variable that `of`, a key of [`Inputs`], is of, and whether `env()` asked for it.
pub(crate) fn variable(of: &str) -> Option<(bool, &str)> {
    let env = of.strip_prefix(ENV).map(|name| (true, name));
    env.or_else(|| of.strip_prefix(VAR).map(|name| (false, name)))
}

/// The value of `variable "name"`, wherever it came from.
pub(crate) fn of_var(name: &str, value: &doze_hcl::Value) -> (String, String) {
    (format!("{VAR}{name}"), print_of(&format!("{value:?}")))
}

/// What the container `i` gets of its `env_file`, which is read when it is made and so belongs to what a daemon started with;
/// `None`: it is no container, or has no such file, or a pipe, which is not opened. An app's is not here: a save of it starts the app again
/// (`doze_engine`'s `env_file`).
pub(crate) fn of_env_file(i: &Instance) -> Option<Inputs> {
    let text = match doze_os::fs::read_regular(Path::new(i.container_env_file()?)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    let mut vars = doze_os::dotenv::parse(&text);
    // The block's own `env` goes before the file.
    match &i.spec {
        Spec::Shared(s) => vars.retain(|name, value| s.settings.env().get(name) == Some(value)),
        _ => vars.retain(|name, _| i.container().is_none_or(|c| !c.env.contains_key(name))),
    }
    Some(noted(&i.name, &vars))
}

/// What is noted of the variables `vars` that `block` gets of its `env_file`.
fn noted(block: &str, vars: &BTreeMap<String, String>) -> Inputs {
    let one = |(name, value): (&String, &String)| {
        let of = format!("{ENV_FILE}{block} {name}");
        (of, print_of(&format!("{name}={value}")))
    };
    let (names, others): (Vec<_>, Vec<_>) = vars
        .iter()
        .partition(|(name, value)| may_be_said(name, value));
    let mut all: Inputs = names.into_iter().map(one).keyed();
    if !others.is_empty() {
        all.insert(
            format!("{ENV_FILE}{block} {NO_NAMES}"),
            print_of(&format!("{others:?}")),
        );
    }
    all.insert(format!("{ENV_FILE}{block}"), READ.to_owned());
    all
}

/// The names of the variables that each container gets otherwise of its `env_file`, by the container. Only of those that
/// have one in both: where the line is new or gone, doze.hcl was edited; and an older doze noted none, or by another
/// rule ([`READ`]). So each name here was one that may be said, of a line that is gone too.
fn env_files(then: &Inputs, now: &Inputs) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let differ = crate::fingerprint::differing(then, now);
    for of in differ.iter().filter_map(|k| k.strip_prefix(ENV_FILE)) {
        let Some((block, name)) = of.split_once(' ') else {
            continue;
        };
        let read = format!("{ENV_FILE}{block}");
        let by_this_rule = |of: &Inputs| of.get(&read).is_some_and(|how| how == READ);
        if by_this_rule(then) && by_this_rule(now) {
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
    /// All of those: also where the files' text differs, and what their `variable` blocks say may be why.
    pub values: Vec<String>,
    /// The variables that a container gets otherwise of its `env_file`, by the container's name; [`NO_NAMES`] among them for
    /// lines that are not said.
    pub env_files: BTreeMap<String, Vec<String>>,
}

impl Edited {
    #[must_use]
    pub fn between(then: &Inputs, now: &Inputs) -> Edited {
        let files = then.get(FILES) != now.get(FILES);
        // One that is asked for in one of them only was put in the file, or taken out.
        let other = now
            .iter()
            .filter(|(k, v)| then.get(*k).is_some_and(|t| t != *v))
            .filter_map(|(k, _)| variable(k));
        let (mut variables, mut values) = (Vec::new(), Vec::new());
        for (of_env, name) in other {
            values.push(name.to_owned());
            // What `variable` says is in the file.
            if of_env || !files {
                variables.push(name.to_owned());
            }
        }
        Edited {
            files,
            env_files: env_files(then, now),
            variables,
            values,
        }
    }

    /// Nothing that a person can change.
    #[must_use]
    pub fn is_none(&self) -> bool {
        !self.files && self.variables.is_empty() && self.env_files.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(of: &[(&str, &str)]) -> Inputs {
        let of = of.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        of.chain([("env_file db".to_owned(), READ.to_owned())])
            .keyed()
    }

    fn said(then: &Inputs, now: &Inputs) -> Vec<String> {
        let edited = Edited::between(then, now);
        edited.env_files.into_values().flatten().collect()
    }

    /// An earlier build wrote more of the lines down as names: neither they, nor that they are gone, are said.
    #[test]
    fn a_line_that_an_older_doze_took_for_a_name_is_not_said() {
        let now = read(&[("env_file db A", "1"), ("env_file db =", "3")]);
        let mut then = read(&[("env_file db A", "4"), ("env_file db hUnter2Zz", "2")]);
        then.insert("env_file db".to_owned(), "read".to_owned());
        assert_eq!(Edited::between(&then, &now), Edited::default());
        let other = read(&[("env_file db =", "5")]);
        assert_eq!(said(&now, &other), [NO_NAMES, "A"], "one is gone");
    }

    /// The record is a file: no key of it has a piece of a pasted secret.
    #[test]
    fn what_is_written_down_has_no_piece_of_a_secret() {
        for last in ["hunter2Zz", "hUnter_2Zz", "HUNTER2"] {
            for tail in [
                "=", "==", "===", "=\"", "==\";", "=\",", "=,", "==\\", "=\\n\"", "= # it",
            ] {
                let text = format!("A=1\nFERNET=\n{last}{tail}\n");
                let said = format!("{:?}", noted("db", &doze_os::dotenv::parse(&text)));
                assert!(!said.to_lowercase().contains("hunter"), "{said}");
                assert!(said.contains("env_file db A") && said.contains("env_file db ="));
            }
        }
    }
}
