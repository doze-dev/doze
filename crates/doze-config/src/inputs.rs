//! What a load was made of: the files' text and the value of each variable it asked for, as prints. The prints of what came
//! out of it ([`crate::fingerprint`]) hold good within one build of doze alone. These are of what people edit, and every
//! build makes them alike, so they tell an edit from another reading of the same file, and a variable from the file.

use crate::files::Files;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// By what each is of: [`FILES`], `env NAME` and `var NAME`.
pub type Inputs = BTreeMap<String, String>;

/// The text of all files.
const FILES: &str = "files";
const ENV: &str = "env ";
const VAR: &str = "var ";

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

/// What of two loads differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    /// The files' text.
    pub files: bool,
    /// The variables that have another value, by name.
    pub variables: Vec<String>,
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
            variables: other.filter_map(name).collect(),
        }
    }

    /// Nothing that a person can change.
    #[must_use]
    pub fn is_none(&self) -> bool {
        !self.files && self.variables.is_empty()
    }
}
