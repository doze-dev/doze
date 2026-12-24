//! Whether another doze would start a stack: the new one's own judgement of its doze.hcl, asked before anything of the
//! stack is stopped (`doze update`'s hand-over). This doze's rules are not the ones that count.
//!
//! The question is `<doze> --json -c <config> lint --to-start`: `doze lint`, which reads the files and what this
//! machine already holds of each module, and refuses besides what `doze up` refuses before it starts anything. It
//! starts, writes, downloads and asks nothing, takes no lock and talks to no daemon, so it is asked under the stack's
//! lock and beside a daemon of any age. `doze up --dry-run` is not enough: it reads only the file's shape (two blocks on
//! one port pass), and it refuses a stack with nothing enabled, whose daemon runs all the same. `__daemon --lint` loads
//! the file whole, but may download modules and pin them in doze.lock.
//!
//! Not known here: what a module says of its block once it runs, whether a module's build can be had, and an address
//! something else holds. The new daemon finds those out as it starts.

use serde::Deserialize;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long the other doze may take: it reads files, and nothing else.
pub(crate) const LIMIT: Duration = Duration::from_secs(30);

/// The other doze's answer: the envelope of its `--json`, as far as it is read here.
#[derive(Deserialize)]
struct Answer {
    ok: bool,
    error: Option<Refusal>,
}

#[derive(Deserialize)]
struct Refusal {
    message: String,
    #[serde(default)]
    exit: u8,
    span: Option<Place>,
}

#[derive(Deserialize)]
struct Place {
    file: String,
    line: usize,
}

/// `Ok` when the doze at `exe` would start the stack of `config` under the doze home `home`; else why not, in its
/// own words, or that it did not say within `limit`.
pub(crate) fn ask(exe: &Path, home: &Path, config: &Path, limit: Duration) -> Result<(), String> {
    let unsaid = |why: &str| {
        Err(format!(
            "the new doze did not say whether it starts this stack's doze.hcl ({why})"
        ))
    };
    let said = match run(exe, home, config, limit) {
        Ok(said) => said,
        Err(why) => return unsaid(&why),
    };
    let Ok(answer) = serde_json::from_str::<Answer>(said.trim()) else {
        return unsaid("its answer could not be read");
    };
    match answer {
        Answer { ok: true, .. } => Ok(()),
        // A doze that does not know the question.
        Answer { error: Some(e), .. } if e.exit == crate::exit::Exit::Usage.code() => {
            unsaid(&e.message)
        }
        Answer { error: Some(e), .. } => {
            let at = e
                .span
                .map(|s| format!("{}:{}: ", s.file, s.line))
                .unwrap_or_default();
            Err(format!(
                "the new doze does not start this stack's doze.hcl: {at}{}",
                e.message
            ))
        }
        Answer { error: None, .. } => unsaid("it refused, and gave no reason"),
    }
}

/// What the doze at `exe` prints, the environment the new daemon would have besides `home`; it is ended at `limit`.
fn run(exe: &Path, home: &Path, config: &Path, limit: Duration) -> Result<String, String> {
    let mut child = Command::new(exe)
        .args(["--json", "-c"])
        .arg(config)
        .args(["lint", "--to-start"])
        .env("DOZE_HOME", home)
        .env_remove("DOZE_APP_CHILD")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("it could not be run: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut out) = child.stdout.take() {
        // On a thread of its own, so that neither a full pipe nor a silent program outlasts the limit.
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = out.read_to_string(&mut text);
            let _ = tx.send(text);
        });
    }
    let start = Instant::now();
    let said = rx.recv_timeout(limit);
    // Its output has ended, so it is about to; one that is still there at the limit is ended.
    while said.is_ok() && start.elapsed() < limit && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(5));
    }
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
        let _ = child.wait();
    }
    said.map_err(|_| format!("no answer within {}s", limit.as_secs()))
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// What is made of a doze that is the shell script `body`, asked for at most `limit`.
    fn asked(tag: &str, body: &str, limit: Duration) -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("doze-accepts-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("doze");
        std::fs::write(&exe, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let said = ask(&exe, &dir, &dir.join("doze.hcl"), limit);
        let _ = std::fs::remove_dir_all(&dir);
        said
    }

    #[test]
    fn one_that_does_not_answer_is_ended_at_the_limit() {
        let start = Instant::now();
        let why = asked("slow", "exec sleep 60", Duration::from_secs(1)).unwrap_err();
        assert!(why.contains("no answer within 1s"), "{why}");
        assert!(start.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn only_a_yes_is_a_yes() {
        let of = |tag: &str, body: &str| asked(tag, body, LIMIT);
        assert_eq!(of("yes", r#"echo '{"ok":true,"data":{}}'"#), Ok(()));
        for (tag, body, said) in [
            ("silent", "exit 0", "could not be read"),
            (
                "old",
                r#"echo '{"ok":false,"error":{"message":"unexpected argument --to-start","exit":2}}'"#,
                "did not say",
            ),
            ("bare", r#"echo '{"ok":false}'"#, "gave no reason"),
            (
                "no",
                r#"echo '{"ok":false,"error":{"message":"m","exit":5,"span":{"file":"doze.hcl","line":3,"column":1}}}'"#,
                "does not start this stack's doze.hcl: doze.hcl:3: m",
            ),
        ] {
            let why = of(tag, body).unwrap_err();
            assert!(why.contains(said), "{tag}: {why}");
        }
    }
}
