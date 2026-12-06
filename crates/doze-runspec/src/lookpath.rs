use crate::Error;
use crate::error::clean_path;

/// What is at a path in the container's root file system, as far as starting a program goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// Nothing is there.
    Missing,
    /// A directory.
    Directory,
    /// A file with no execute bit.
    NotExecutable,
    /// A file that can be executed.
    Executable,
}

/// Finds the program to execute for `argv0`, as Go's `exec.LookPath` does inside runc.
///
/// A name with a slash is used as it is and must be executable. Any other name is looked for in each directory of
/// `path` (the container's `PATH`; an empty element is the working directory). `probe` is asked about absolute,
/// cleaned paths inside the container; relative ones are resolved against `cwd` first. The result is the path as
/// Go would return it.
///
/// # Errors
/// `exec: "name": executable file not found in $PATH` (exit code 127) when nothing matches, and for a name with a
/// slash `stat name: no such file or directory` (127), `permission denied` or `is a directory: permission denied` (126).
pub fn look_path(
    argv0: &str,
    path: Option<&str>,
    cwd: &str,
    mut probe: impl FnMut(&str) -> FileKind,
) -> Result<String, Error> {
    let fail = |why: String, exit_code| Error::Exec {
        message: format!("exec: {argv0:?}: {why}"),
        exit_code,
    };
    let absolute = |candidate: &str| {
        if candidate.starts_with('/') {
            clean_path(candidate)
        } else {
            clean_path(&format!("{cwd}/{candidate}"))
        }
    };
    if argv0.contains('/') {
        return match probe(&absolute(argv0)) {
            FileKind::Executable => Ok(argv0.to_owned()),
            FileKind::Missing => Err(fail(
                format!("stat {argv0}: no such file or directory"),
                127,
            )),
            FileKind::Directory => Err(fail("is a directory: permission denied".to_owned(), 126)),
            FileKind::NotExecutable => Err(fail("permission denied".to_owned(), 126)),
        };
    }
    for dir in path.unwrap_or("").split(':') {
        let dir = if dir.is_empty() { "." } else { dir };
        let candidate = clean_path(&format!("{dir}/{argv0}"));
        if probe(&absolute(&candidate)) != FileKind::Executable {
            continue;
        }
        if !candidate.starts_with('/') {
            return Err(fail(
                "cannot run executable found relative to current directory".to_owned(),
                126,
            ));
        }
        return Ok(candidate);
    }
    Err(fail("executable file not found in $PATH".to_owned(), 127))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(path: &str) -> FileKind {
        match path {
            "/usr/bin/env" | "/bin/sh" | "/app/run.sh" | "/app/bin/tool" => FileKind::Executable,
            "/bin" | "/usr/bin" | "/app" | "/usr/bin/dir" => FileKind::Directory,
            "/etc/passwd" | "/bin/data" => FileKind::NotExecutable,
            _ => FileKind::Missing,
        }
    }

    const PATH: Option<&str> = Some("/usr/local/bin:/usr/bin:/bin");

    fn err(argv0: &str, path: Option<&str>) -> (String, u8) {
        match look_path(argv0, path, "/app", fs).unwrap_err() {
            Error::Exec { message, exit_code } => (message, exit_code),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn finds_in_path_order() {
        assert_eq!(look_path("sh", PATH, "/", fs).unwrap(), "/bin/sh");
        assert_eq!(look_path("env", PATH, "/", fs).unwrap(), "/usr/bin/env");
    }

    #[test]
    fn not_found_is_127_in_gos_words() {
        assert_eq!(
            err("nope", PATH),
            (
                "exec: \"nope\": executable file not found in $PATH".to_owned(),
                127
            )
        );
        assert_eq!(err("sh", None).1, 127);
        assert_eq!(err("data", PATH).1, 127);
        assert_eq!(err("dir", PATH).1, 127);
        assert_eq!(err("", PATH).1, 127);
    }

    #[test]
    fn a_slash_means_no_search() {
        assert_eq!(look_path("/bin/sh", None, "/", fs).unwrap(), "/bin/sh");
        assert_eq!(look_path("./run.sh", PATH, "/app", fs).unwrap(), "./run.sh");
        assert_eq!(look_path("bin/tool", PATH, "/app", fs).unwrap(), "bin/tool");
        assert_eq!(
            err("/bin/nope", PATH),
            (
                "exec: \"/bin/nope\": stat /bin/nope: no such file or directory".to_owned(),
                127
            )
        );
        assert_eq!(
            err("/etc/passwd", PATH),
            ("exec: \"/etc/passwd\": permission denied".to_owned(), 126)
        );
        assert_eq!(err("/bin", PATH).1, 126);
    }

    #[test]
    fn a_relative_path_entry_is_refused_as_go_refuses_it() {
        let (message, code) = err("run.sh", Some("/nowhere::/bin"));
        assert!(message.ends_with("cannot run executable found relative to current directory"));
        assert_eq!(code, 126);
    }
}
