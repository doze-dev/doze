//! `.env`, as far as `doze init` needs it: which names it sets, and the value of a port or of an image's tag. A value
//! that may be a secret is never taken from here into doze.hcl.

use std::collections::BTreeMap;

/// The names `text` sets, with their values, as Compose reads the file.
// fuzz:parser fuzz_project_files
pub fn dotenv(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty() && !line.starts_with('#') {
            out.insert(name.to_owned(), unquoted(value.trim()).to_owned());
        }
    }
    out
}

/// A value without its quotes; one that has none ends before ` #`.
fn unquoted(v: &str) -> &str {
    for q in ['"', '\''] {
        if let Some((inside, _)) = v.strip_prefix(q).and_then(|r| r.split_once(q)) {
            return inside;
        }
    }
    v.split(" #").next().unwrap_or(v).trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_values() {
        let got = dotenv(
            "# A=1\nTAG=16 # the version\nexport P=\"a # b\"\nQ='x' # y\nEMPTY=\nnot a line\n",
        );
        let want = [("TAG", "16"), ("P", "a # b"), ("Q", "x"), ("EMPTY", "")];
        let want = want.map(|(k, v)| (k.to_owned(), v.to_owned()));
        assert_eq!(got, BTreeMap::from(want));
    }
}
