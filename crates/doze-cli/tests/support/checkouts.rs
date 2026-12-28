//! Folders with one and the same project in them, as checkouts are, in one doze home.

use crate::{fixture, setup};
use doze_cli::Terminals;
use doze_projects::StackKey;
use std::path::{Path, PathBuf};

/// As the app starts a stack: in the project's folder.
pub(crate) const APP: &[&str] = &["--json", "-y", "up", "--last"];
pub(crate) struct World {
    pub(crate) sb: fixture::Sandbox,
    pub(crate) host: fixture::FakeHost,
}

impl World {
    pub(crate) fn new() -> World {
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        World { sb, host }
    }

    pub(crate) fn at(&self, name: &str) -> PathBuf {
        self.sb.root.join("code").join(name)
    }

    pub(crate) fn project(&self, name: &str) -> PathBuf {
        let dir = self.at(name);
        std::fs::create_dir_all(&dir).unwrap();
        self.write(&dir.join("doze.hcl"), "");
        dir
    }

    pub(crate) fn write(&self, config: &Path, more: &str) {
        let hcl = format!(
            "stack = \"shop\"\nhome = \"{}\"\n{more}\napp \"notes\" {{\n  run = \"sleep 600\"\n}}\n",
            self.sb.home().display()
        );
        std::fs::write(config, hcl).unwrap();
    }

    pub(crate) fn run(&self, cwd: &Path, args: &[&str]) -> fixture::Ran {
        let nobody = Terminals::default();
        fixture::run_in(&self.sb, &self.host, nobody, false, cwd, args)
    }

    /// A person is there, and answers.
    pub(crate) fn asked(&self, cwd: &Path, args: &[&str], answer: &str) -> fixture::Ran {
        let person = Terminals {
            stdin: true,
            stdout: true,
            stderr: true,
        };
        self.host.answers.borrow_mut().push_back(answer.to_owned());
        fixture::run_in(&self.sb, &self.host, person, false, cwd, args)
    }

    pub(crate) fn ok(&self, cwd: &Path, args: &[&str]) -> fixture::Ran {
        let ran = self.run(cwd, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        ran
    }

    pub(crate) fn key(&self, project: &Path) -> StackKey {
        StackKey::for_config(&self.sb.home(), &project.join("doze.hcl"))
    }

    /// It ran in `cwd`, and has something. `id`: by a doze that notes which folder it was.
    pub(crate) fn ran(&self, cwd: &Path, id: bool, notes: bool) -> StackKey {
        self.ok(cwd, APP);
        self.ok(cwd, &["down"]);
        let key = self.key(cwd);
        has(&key, notes);
        if !id {
            doze_projects::update(key.dir(), |p| p.extra.clear()).unwrap();
        }
        key
    }
}

fn file(notes: bool) -> &'static str {
    if notes { "last-container.json" } else { "mine" }
}

pub(crate) fn has(key: &StackKey, notes: bool) {
    let block = key.dir().join("clusters/notes");
    std::fs::create_dir_all(&block).unwrap();
    std::fs::write(block.join(file(notes)), "{}").unwrap();
}

pub(crate) fn holds(key: &StackKey, notes: bool) -> bool {
    key.dir().join("clusters/notes").join(file(notes)).exists()
}

pub(crate) fn serves(key: &StackKey) -> bool {
    doze_projects::daemon_pid(key).is_some_and(|p| p.alive)
}

impl Drop for World {
    fn drop(&mut self) {
        let all = std::fs::read_dir(self.sb.home().join("projects"));
        for e in all.into_iter().flatten().flatten() {
            let key = StackKey::new(e.path());
            if key.socket().exists()
                && let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive)
            {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}
