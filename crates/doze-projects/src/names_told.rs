//! That a person was told, of this project, that `.doze` names are not set up on this machine: once is enough for one who
//! does without them. `doze doctor` goes on saying it.

use crate::Project;
use crate::record::Raw;
use std::path::Path;

const KEY: &str = "names_told";

/// Whether it was said for the project of the state folder `dir`.
#[must_use]
pub fn told(dir: &Path) -> bool {
    let record = crate::load(dir).ok().flatten();
    record.is_some_and(|p| p.extra.contains_key(KEY))
}

/// Notes in the record `p` that it was said.
pub fn note(p: &mut Project) {
    p.extra.insert(KEY.to_owned(), Raw(b"true".to_vec()));
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_is_kept_with_the_project() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!told(dir.path()));
        crate::update(dir.path(), |p| p.name = "shop".into()).unwrap();
        assert!(!told(dir.path()));
        crate::update(dir.path(), note).unwrap();
        crate::update(dir.path(), |p| p.last_set = vec!["db".into()]).unwrap();
        assert!(told(dir.path()));
    }
}
