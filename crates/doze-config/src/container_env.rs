//! What a container gets of its `env_file`. It is part of what the container is made with, so it is read wherever that is
//! worked out, more than once, and a named pipe, which gives it once, will not do. One that is there and cannot be read
//! keeps the container from being started: a database that sets itself up without its password keeps that for good. One
//! that is not there gives nothing, and `doze lint` says so.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// What an `env_file` gives.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FromFile {
    pub vars: BTreeMap<String, String>,
    /// Why there are none though there is something at that path, for a person, with what to do.
    pub unread: Option<String>,
}

/// Of the file at `path`; an empty one means that the block has no `env_file`.
#[must_use]
pub fn from_file(path: &str) -> FromFile {
    if path.is_empty() {
        return FromFile::default();
    }
    match doze_os::dotenv::read(Path::new(path)) {
        Ok(vars) => FromFile { vars, unread: None },
        Err(e) if e.kind() == io::ErrorKind::NotFound => FromFile::default(),
        Err(e) => FromFile {
            vars: BTreeMap::new(),
            unread: Some(format!(
                "its env_file {path} cannot be read: {e}\nfix: a container needs a file there that you may read, or its variables in env. Then run doze up"
            )),
        },
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn only_what_is_there_and_cannot_be_read_is_a_reason() {
        let dir = std::env::temp_dir().join(format!("doze-container-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let of = |name: &str| from_file(&dir.join(name).to_string_lossy());
        std::fs::write(dir.join("good"), "A=1\n").unwrap();
        assert_eq!(of("good").vars["A"], "1");
        for nothing in [from_file(""), of("not-there"), from_file("/dev/null")] {
            assert_eq!(nothing, FromFile::default());
        }
        std::os::unix::fs::symlink("/dev/null", dir.join("null")).unwrap();
        assert_eq!(of("null"), FromFile::default());

        std::fs::write(dir.join("bytes"), b"PASSWORD=\xff\xfe\n").unwrap();
        let mkfifo = std::process::Command::new("mkfifo")
            .arg(dir.join("pipe"))
            .status();
        assert!(mkfifo.unwrap().success());
        std::fs::write(dir.join("shut"), "A=1\n").unwrap();
        let none = std::fs::Permissions::from_mode(0o0);
        std::fs::set_permissions(dir.join("shut"), none).unwrap();
        let mut bad = vec![
            ("bytes", "it is not UTF-8 text"),
            ("pipe", "it is not a regular file"),
        ];
        // Root may read any file.
        if std::fs::read(dir.join("shut")).is_err() {
            bad.push(("shut", "ermission denied"));
        }
        for (name, says) in bad {
            let said = of(name);
            assert!(said.vars.is_empty(), "{name}");
            let why = said.unread.unwrap();
            assert!(why.contains(says) && why.contains(name), "{why}");
            assert!(!why.contains("PASSWORD"), "{why}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
