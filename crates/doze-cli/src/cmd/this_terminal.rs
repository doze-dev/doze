//! What the environment of this terminal has that a project in use has not: one that came back after a restart runs in the
//! environment of the login shell, and `doze up` gives it a terminal's only while nothing of it is awake. The names of the
//! variables are said, never a value, nor a name that may be part of a secret (`doze_os::dotenv::may_be_said`).

use crate::ctx::Ctx;
use crate::notice::Notices;
use crate::stack::Stack;
use doze_order::Keyed as _;
use doze_os::{dotenv, identity};
use std::collections::BTreeMap;
use std::path::Path;

type Env = BTreeMap<String, String>;

/// Variables of the terminal, its session or the program that opened it: another one there makes no difference to an app.
const OF_THE_TERMINAL: [&str; 43] = [
    "_",
    "PWD",
    "OLDPWD",
    "SHLVL",
    "COLUMNS",
    "LINES",
    "TERM",
    "TERMINFO",
    "TERMINFO_DIRS",
    "TERMINAL_EMULATOR",
    "COLORTERM",
    "COLORFGBG",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "WINDOWID",
    "VTE_VERSION",
    "STY",
    "TMUX",
    "TMUX_PANE",
    "NVIM",
    "INSIDE_EMACS",
    "LANG",
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "SSH_CLIENT",
    "SSH_CONNECTION",
    "SSH_TTY",
    "SECURITYSESSIONID",
    "COMMAND_MODE",
    "MallocNanoZone",
    "LaunchInstanceID",
    "OSLogRateLimit",
    "GIT_ASKPASS",
    "INVOCATION_ID",
    "JOURNAL_STREAM",
    "DESKTOP_SESSION",
    "DESKTOP_STARTUP_ID",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "XDG_CURRENT_DESKTOP",
    "XDG_DATA_DIRS",
    "XDG_SEAT",
    "XDG_VTNR",
];

/// The same, by how their names begin.
const OF_THE_TERMINAL_FROM: [&str; 22] = [
    // doze's own say how a doze works, not what an app gets.
    "DOZE_",
    "TERM_",
    "LC_",
    "ITERM_",
    "KITTY_",
    "WEZTERM_",
    "GHOSTTY_",
    "ALACRITTY_",
    "KONSOLE_",
    "GNOME_TERMINAL_",
    "WT_",
    "VSCODE_",
    "ZED_TERM",
    "CURSOR_TRACE",
    "XPC_",
    "__CF",
    "XDG_SESSION_",
    "SYSTEMD_",
    // What they keep for themselves; what they set for a folder has its own names.
    "DIRENV_",
    "FNM_MULTISHELL",
    "STARSHIP_",
    "npm_",
];

/// How many names are said.
const MOST: usize = 5;

/// Says it in `notices` when it is so of the running `stack`.
pub(crate) fn not_taken(ctx: &Ctx<'_>, notices: &mut Notices, stack: &Stack) {
    let by_app = ctx.var(doze_os::shell_env::NOTE_ENV).is_some();
    if by_app || !crate::after_restart::runs_asleep(stack.key.dir()) {
        return;
    }
    let of = |pid| -> Option<Env> {
        let all: Env = identity::environment(pid)?.into_iter().keyed();
        // The system does not say it of every program.
        (!all.is_empty()).then_some(all)
    };
    let project = crate::cmd::down::identify(&stack.key).and_then(of);
    if let (Some(here), Some(there)) = (of(std::process::id()), project)
        && let Some(names) = differing(&here, &there)
    {
        notices.add(format!(
            "the project is in use, with the environment of your login shell since the restart; what this terminal has beside it, it did not get: {names}. doze down && doze up gives it this terminal's environment"
        ));
    }
}

/// The names of what `here` has and `there` has not, or has otherwise; `None` when nothing of that matters.
fn differing(here: &Env, there: &Env) -> Option<String> {
    let differ = here.iter().filter(|(name, value)| {
        matters(name)
            && match name.as_str() {
                "PATH" => has_more(value, there.get("PATH"), here.get("FNM_MULTISHELL_PATH")),
                _ => there.get(*name) != Some(*value),
            }
    });
    let (said, unsaid): (Vec<_>, Vec<_>) =
        differ.partition(|(name, value)| dotenv::may_be_said(name, value));
    let mut all: Vec<String> = said.iter().take(MOST).map(|(n, _)| (*n).clone()).collect();
    match said.len().saturating_sub(MOST) {
        0 => {}
        more => all.push(format!("{more} more")),
    }
    match unsaid.len() {
        0 => {}
        1 => all.push("one whose name is not shown, for it may be a secret".into()),
        n => all.push(format!(
            "{n} whose names are not shown, for they may be secrets"
        )),
    }
    (!all.is_empty()).then(|| crate::cmd::backup::listed(&all))
}

fn matters(name: &str) -> bool {
    !OF_THE_TERMINAL.contains(&name) && !OF_THE_TERMINAL_FROM.iter().any(|p| name.starts_with(p))
}

/// Whether `here` finds programs in a folder that `there` does not look in. fnm has one of its own for each terminal
/// (`own`).
fn has_more(here: &str, there: Option<&String>, own: Option<&String>) -> bool {
    let there = there.map(String::as_str).unwrap_or_default();
    let known: Vec<_> = std::env::split_paths(there).collect();
    let own = |dir: &Path| own.is_some_and(|own| dir.starts_with(own));
    std::env::split_paths(here)
        .any(|dir| !dir.as_os_str().is_empty() && !own(&dir) && !known.contains(&dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(all: &[(&str, &str)]) -> Env {
        all.iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .keyed()
    }

    #[test]
    fn only_what_matters_to_an_app_is_said_and_never_a_value() {
        // What stands between two folders is not the same on every system.
        let path = |dirs: &[&str]| std::env::join_paths(dirs).unwrap().into_string().unwrap();
        let (old, new) = (
            path(&["/usr/bin", "/bin"]),
            path(&["/bin", "/tmp/fnm_1/bin"]),
        );
        let there = env(&[("PATH", old.as_str()), ("HOME", "/h"), ("TERM", "dumb")]);
        let same = [
            ("PATH", new.as_str()),
            ("FNM_MULTISHELL_PATH", "/tmp/fnm_1"),
            ("HOME", "/h"),
            ("TERM", "xterm"),
            ("TERM_SESSION_ID", "7"),
            ("LC_CTYPE", "UTF-8"),
            ("SHLVL", "3"),
            ("DOZE_ZONE", "off"),
        ];
        assert_eq!(differing(&env(&same), &there), None);
        // Names that only begin alike are a person's own.
        for name in ["TERMKEY", "SSH_KEY_ID", "CURSOR_API_KEY", "XDG_TOKEN"] {
            assert!(matters(name), "{name}");
        }
        // What this terminal lacks is no loss to say.
        assert_eq!(differing(&Env::new(), &there), None);

        let more = [
            ("API_KEY", "canary"),
            ("HOME", "/other"),
            ("PATH", "/venv/bin"),
        ];
        let said = differing(&env(&more), &there).unwrap_or_default();
        assert_eq!(said, "API_KEY, HOME and PATH");
    }

    #[test]
    fn a_name_that_may_be_a_secret_is_counted_and_many_are_cut_short() {
        let odd = env(&[("ZW5kIG9mIGEga2V5", "="), ("A", "1")]);
        let said = differing(&odd, &Env::new()).unwrap_or_default();
        assert_eq!(
            said,
            "A and one whose name is not shown, for it may be a secret"
        );
        let many = ["A", "B", "C", "D", "E", "F", "G"].map(|n| (n, "1"));
        let said = differing(&env(&many), &Env::new()).unwrap_or_default();
        assert_eq!(said, "A, B, C, D, E and 2 more");
    }
}
