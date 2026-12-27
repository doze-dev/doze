//! Whether another doze would start a stack: the new one's own judgement of its doze.hcl, asked before anything of the
//! stack is stopped (`doze update`'s hand-over). This doze's rules are not the ones that count.
//!
//! The question is `<doze> --json -c <config> lint --to-start`: that doze's own [`crate::config::whole::starts`]. It reads
//! the files and what this machine already holds of each module; it starts, writes, downloads and asks nothing, takes
//! no lock and talks to no daemon, so it is asked under the stack's lock and beside a daemon of any age. `doze up
//! --dry-run` is not enough: it refuses a stack with nothing enabled, whose daemon runs all the same. `__daemon --lint`
//! loads the file with its modules, but may download them and pin them in doze.lock.

use serde::Deserialize;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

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
    let Ok(answer) = serde_json::from_slice::<Answer>(said.trim().as_bytes()) else {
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
    let mut cmd = Command::new(exe);
    cmd.args(["--json", "-c"])
        .arg(config)
        .args(["lint", "--to-start"])
        .env("DOZE_HOME", home)
        .env_remove("DOZE_APP_CHILD");
    doze_os::answer::within(&mut cmd, limit)
        .map(|said| String::from_utf8_lossy(&said.out).into_owned())
        .map_err(|unsaid| unsaid.to_string())
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// What is made of a doze that is the shell script `body`, asked for at most `limit`.
    fn asked(tag: &str, body: &str, limit: Duration) -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("doze-accepts-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("doze");
        // Written by a child: while this process has it open for writing, so has a program that another test starts, and
        // Linux then refuses to run it ("Text file busy").
        let wrote = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$0\" && chmod 755 \"$0\"",
            ])
            .args([exe.as_os_str(), std::ffi::OsStr::new(body)])
            .status()
            .unwrap();
        assert!(wrote.success());
        let said = ask(&exe, &dir, &dir.join("doze.hcl"), limit);
        let _ = std::fs::remove_dir_all(&dir);
        said
    }

    #[test]
    fn one_that_does_not_answer_is_ended_at_the_limit() {
        let start = Instant::now();
        let why = asked("slow", "exec sleep 60", Duration::from_secs(1)).unwrap_err();
        assert!(why.contains("no answer within 1 s"), "{why}");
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
