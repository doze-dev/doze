//! Where a project is, as its record says it: its doze.hcl, in one form whichever way a command was told. `-c <folder>` reads
//! every `*.hcl` in the folder, which is noted beside it for whoever starts the project again.

use crate::Project;
use crate::moved::{note_folder, put, text};
use crate::paths::slug_of_root;
use std::path::{Path, PathBuf};

/// The field that says that the whole folder is read.
const WHOLE: &str = "reads_folder";

/// The doze.hcl that `config` means, which may be the project's folder.
#[must_use]
pub fn file_of(config: &Path) -> PathBuf {
    match config.is_dir() {
        true => config.join("doze.hcl"),
        false => config.to_path_buf(),
    }
}

impl Project {
    /// Notes that the project is the one of `config`, an absolute path: its doze.hcl, or its folder.
    pub fn is_at(&mut self, config: &Path) {
        self.config = file_of(config).to_string_lossy().into_owned();
        match config.is_dir() {
            true => put(self, WHOLE, "yes"),
            false => drop(self.extra.remove(WHOLE)),
        }
        note_folder(self, config);
    }

    /// The record of an older doze that was told the folder has that as its `config`: known by the name of the state folder,
    /// which the project's folder gave it. By the spelling alone, for the folder may have moved, or be on a disk that hangs.
    pub(crate) fn mend_folder(&mut self) {
        let Some(state) = self
            .dir()
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
        else {
            return;
        };
        let told = PathBuf::from(&self.config);
        // macOS has `/tmp` and `/var` in `/private`.
        let real = Path::new("/private").join(told.strip_prefix("/").unwrap_or(&told));
        if told.is_absolute()
            && [&told, &real]
                .into_iter()
                .any(|at| slug_of_root(at) == state)
        {
            self.config = told.join("doze.hcl").to_string_lossy().into_owned();
            put(self, WHOLE, "yes");
        }
    }

    /// What a daemon of it is started with: its doze.hcl, or the folder when all of that is read.
    #[must_use]
    pub fn starts_with(&self) -> PathBuf {
        let config = PathBuf::from(&self.config);
        let whole = text(self, WHOLE).and_then(|_| config.parent().map(Path::to_path_buf));
        whole.unwrap_or(config)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_and_its_file_are_written_down_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let (state, folder) = (dir.path().join("state"), dir.path().join("shop"));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("doze.hcl");
        std::fs::write(&file, "").unwrap();
        for (told, starts) in [(&folder, &folder), (&file, &file), (&folder, &folder)] {
            crate::update(&state, |p| p.is_at(told)).unwrap();
            let p = crate::load(&state).unwrap().unwrap();
            assert_eq!(Path::new(&p.config), file, "{told:?}");
            assert_eq!(p.starts_with(), *starts, "{told:?}");
        }
    }

    /// What a released doze wrote after `up -c <folder>`, read once that folder has moved away.
    #[test]
    fn an_older_record_of_a_folder_is_read_as_its_doze_hcl() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let folder = crate::paths::real(dir.path()).join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        let key = crate::StackKey::for_config(&home, &folder);
        std::fs::remove_dir(&folder).unwrap();
        let written = |config: &Path| {
            crate::update(key.dir(), |p| {
                p.config = config.to_string_lossy().into_owned()
            })
            .unwrap();
            crate::load(key.dir()).unwrap().unwrap()
        };
        let p = written(&folder);
        assert_eq!(Path::new(&p.config), folder.join("doze.hcl"));
        assert_eq!(p.starts_with(), folder);
        // A file that is not called .hcl is no folder.
        let file = folder.join("shop.conf");
        let key = crate::StackKey::for_config(&home, &file);
        crate::update(key.dir(), |p| {
            p.config = file.to_string_lossy().into_owned()
        })
        .unwrap();
        let p = crate::load(key.dir()).unwrap().unwrap();
        assert_eq!(Path::new(&p.config), file);
    }

    /// Its state folder is not free for another to take.
    #[test]
    fn a_folder_without_a_doze_hcl_still_has_its_state() {
        let dir = tempfile::tempdir().unwrap();
        let folder = crate::paths::real(dir.path()).join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("apps.hcl"), "").unwrap();
        let key = crate::StackKey::for_config(&dir.path().join("home"), &folder);
        std::fs::create_dir_all(key.dir()).unwrap();
        crate::update(key.dir(), |p| p.is_at(&folder)).unwrap();
        assert_eq!(crate::legacy::owned_by_record(&key), Some(folder));
    }
}
