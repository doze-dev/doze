//! What of doze.hcl the running stack does not have yet, for `doze status`: the comparison `doze sync` makes
//! ([`Drift`]), in a line.

use crate::cmd::drift::Drift;
use crate::stack::Stack;
use doze_config::Config;
use doze_control::Connection;
use doze_order::Order;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What differs in `cfg`, read just now, from what the daemon on `conn` started with; `None`: nothing.
pub(crate) fn of(stack: &Stack, cfg: &Config, conn: &Connection) -> Option<String> {
    Drift::of(stack, cfg, conn).not_applied()
}

/// [`of`], asked for each frame of `status -w`: the config is only read when a file it is made of was saved.
pub(crate) struct Followed<'a> {
    stack: &'a Stack,
    conn: &'a Connection,
    /// The `env_file`s it names, wherever they are, and the daemon's record, which is written anew when it takes an edited
    /// `url`.
    beside: Vec<PathBuf>,
    files: Files,
    said: Option<String>,
}

impl<'a> Followed<'a> {
    pub(crate) fn new(stack: &'a Stack, conn: &'a Connection) -> Followed<'a> {
        Followed {
            stack,
            conn,
            beside: vec![stack.run_dir().blocks_file()],
            files: Files::default(),
            said: None,
        }
    }

    /// What is not applied now. While the file does not load, what was said last.
    pub(crate) fn now(&mut self) -> Option<String> {
        // Looked at before the read, so a save during it is seen the next time.
        if self.files.saved(&self.stack.project.dir, &self.beside)
            && let Ok(cfg) = self.stack.loader.shape(&self.stack.project)
        {
            let env_files = cfg.instances.iter().filter_map(|i| i.container_env_file());
            self.beside.truncate(1);
            self.beside.extend(env_files.map(PathBuf::from));
            self.said = of(self.stack, &cfg, self.conn);
        }
        self.said.clone()
    }
}

/// A file as last seen: where it is, when it was saved and its size.
type Stamp = (PathBuf, Option<SystemTime>, u64);

/// The files a config is made of, as last seen.
#[derive(Default)]
struct Files(Option<Vec<Stamp>>);

impl Files {
    /// Whether one was saved, made or deleted since the last look: those of the config's folder `dir`, and `beside`.
    fn saved(&mut self, dir: &Path, beside: &[PathBuf]) -> bool {
        let folder = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut now: Vec<Stamp> = folder
            .map(|e| e.path())
            .filter(|p| is_read(p))
            .chain(beside.iter().cloned())
            .map(|p| {
                let m = std::fs::metadata(&p).ok();
                let saved = m.as_ref().and_then(|m| m.modified().ok());
                (p, saved, m.map_or(0, |m| m.len()))
            })
            .collect();
        now.order_by(|a, b| a.0.cmp(&b.0));
        let same = self.0.as_ref() == Some(&now);
        self.0 = Some(now);
        !same
    }
}

/// Whether a config may be read from this file of its folder.
fn is_read(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let own = [doze_config::dotenv::NAME, crate::lock::FILE];
    own.contains(&&*name) || name.ends_with(".hcl") || name.ends_with(".vars")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// `status -w` draws every second or so: nothing is read again for that.
    #[test]
    fn a_config_is_read_again_only_when_a_file_of_it_was_saved() {
        let (t, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut files = Files::default();
        let beside = [elsewhere.path().join("db.env")];
        let write = |p: &Path, text: &str| std::fs::write(p, text).unwrap();
        write(&t.path().join("doze.hcl"), "1");
        assert!(files.saved(t.path(), &beside), "the first look");
        assert!(!files.saved(t.path(), &beside));
        write(&t.path().join("main.ts"), "not of the config");
        assert!(!files.saved(t.path(), &beside));
        for name in [
            "doze.hcl",
            ".env",
            "more.doze.hcl",
            "a.auto.doze.vars",
            "doze.lock",
        ] {
            write(&t.path().join(name), "saved");
            assert!(files.saved(t.path(), &beside), "{name}");
            assert!(!files.saved(t.path(), &beside), "{name}");
        }
        write(&beside[0], "K=1");
        assert!(files.saved(t.path(), &beside));
        std::fs::remove_file(t.path().join(".env")).unwrap();
        assert!(files.saved(t.path(), &beside), "one that is gone");
    }
}
