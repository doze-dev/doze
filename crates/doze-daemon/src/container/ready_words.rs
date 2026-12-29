//! What the containers engine says of a `ready` command that did not pass, without the command: a password can be in it, or in
//! what it printed, and why a container is late goes to the daemon's log, to every client and into a bug report.

use super::request::Want;
use std::borrow::Cow;

/// What stands for the command. A person has it in doze.hcl.
pub(super) const COMMAND: &str = "its `ready` command";
const HIDDEN: &str = "***";
/// A shorter value says nothing, and would be found in every other word.
const LEAST: usize = 4;

/// `why` without the `ready` command of `want`, and without the values that it, or the container's variables, have.
pub(super) fn without_command(why: &str, want: &Want) -> String {
    let Some(p) = want.ready.as_ref().filter(|p| p.kind == "exec") else {
        return why.to_owned();
    };
    // As the engine writes it: a line break is a space there.
    let shown = |c: char| match c {
        '\n' | '\r' | '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    };
    let command: String = p.arg.chars().filter_map(shown).collect();
    let mut out = why.to_owned();
    for arg in [&p.arg, &command] {
        out = out.replace(&format!("`/bin/sh -c {arg}`"), COMMAND);
        out = out.replace(arg.as_str(), COMMAND);
    }
    let env = want.request.env.iter().filter_map(|e| e.split_once('='));
    let mut secret: Vec<&str> = env
        .map(|(_, value)| value)
        .chain(values(&command))
        .collect();
    // The longest first: one can be a part of another.
    secret.sort_by_key(|v| std::cmp::Reverse(v.len()));
    for value in secret.into_iter().filter(|v| v.len() >= LEAST) {
        out = out.replace(value, HIDDEN);
    }
    out
}

/// What the engine writes into a container's own log when it is late, as this program passes that log on.
pub(super) fn line_without_command(text: &[u8]) -> Cow<'_, [u8]> {
    const SHELL: &str = "`/bin/sh -c ";
    let own = std::str::from_utf8(text)
        .ok()
        .filter(|t| t.contains("doze: not ready"));
    let Some(text_its) = own.filter(|t| t.contains(SHELL)) else {
        return Cow::Borrowed(text);
    };
    let line = |line: &str| {
        let (Some(at), Some(end)) = (line.find(SHELL), line.rfind('`')) else {
            return line.to_owned();
        };
        let command = line.get(at + SHELL.len()..end);
        let Some(command) = command.filter(|_| line.starts_with("doze: not ready")) else {
            return line.to_owned();
        };
        let mut out = line.replace(&line[at..=end], COMMAND);
        for value in values(command).filter(|v| v.len() >= LEAST) {
            out = out.replace(value, HIDDEN);
        }
        out
    };
    let lines: String = text_its.split_inclusive('\n').map(line).collect();
    Cow::Owned(lines.into_bytes())
}

/// What `command` gives as a value: after `=`, glued to `-p`, and the password in an address.
fn values(command: &str) -> impl Iterator<Item = &str> {
    let words = command.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';'));
    words.filter_map(|w| match (password(w), w.split_once('=')) {
        (Some(password), _) => Some(password),
        (None, Some((_, value))) => Some(value),
        (None, None) => w.strip_prefix("-p"),
    })
}

/// The one in `postgres://user:password@host`.
fn password(word: &str) -> Option<&str> {
    let (who, _) = word.split_once("://")?.1.split_once('@')?;
    who.split_once(':').map(|(_, password)| password)
}

#[cfg(test)]
#[path = "ready_words_tests.rs"]
mod tests;
