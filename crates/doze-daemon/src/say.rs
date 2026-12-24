//! What the daemon says in its own log: its stderr, which `doze up` and the app point at `run/doze.log`. This is the
//! one way a line gets there, and it cannot fail the daemon ([`doze_os::log_line`]): a line that cannot be written,
//! because the log's disk is full, is dropped. `eprintln!` would abort the daemon there, mid-stop, with its engines
//! still running.

use std::fmt::Arguments;

/// One line of the daemon's own: `doze daemon: <what>`.
pub(crate) fn say(what: Arguments<'_>) {
    line(format_args!("doze daemon: {what}"));
}

/// One line exactly as given: a line another part wrote whole (the resolver's, a module's notice, a container's).
pub(crate) fn line(text: Arguments<'_>) {
    doze_os::log_line::line(text);
}

#[cfg(test)]
mod tests {
    /// No file of the daemon writes to stderr any other way: every `eprintln!` here would abort the daemon when its
    /// log cannot be written.
    #[test]
    fn nothing_in_the_daemon_writes_its_log_another_way() {
        let mut found = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "say.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                if ["eprintln!(", "eprint!(", "macro_rules! say"]
                    .iter()
                    .any(|m| code.contains(m))
                {
                    found.push(path);
                }
            }
        }
        assert!(
            found.is_empty(),
            "write these lines with crate::say: {found:?}"
        );
    }
}
