//! What is hidden until the person asks: a value under a name that looks secret (a password, a token, a key), the
//! password in an address (`postgres://app:…@db`), and what looks like a key by itself, wherever it stands: in a
//! variable, in an argument of a command, in a label. It hides too much rather than too little; `v` shows it all.

use serde_json::Value;

/// The mask written in place of what is hidden.
pub const MASK: &str = "••••••••";

/// The parts of a name that say it holds a secret.
const PARTS: [&str; 16] = [
    "PASSWORD",
    "PASSWD",
    "PASS",
    "PWD",
    "PASSPHRASE",
    "PAT",
    "JWT",
    "SECRET",
    "TOKEN",
    "KEY",
    "CREDENTIALS",
    "PRIVATE",
    "AUTH",
    "AUTHORIZATION",
    "REQUIREPASS",
    "MASTERAUTH",
];

/// How a part ends that has another word written against the secret's (`PGPASSWORD`, `apikey`).
const ENDS: [&str; 10] = [
    "PASSWORD",
    "PASSWD",
    "PASSPHRASE",
    "SECRET",
    "TOKEN",
    "APIKEY",
    "ACCESSKEY",
    "SECRETKEY",
    "PRIVATEKEY",
    "BASICAUTH",
];

/// How the keys and tokens begin that their makers mark as such.
const STARTS: [&str; 22] = [
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "rk_test_",
    "whsec_",
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xapp-",
    "npm_",
    "pypi-",
    "hf_",
    "shpat_",
    "AIza",
    "SG.",
];

/// Whether `name` looks like it holds a secret: one of its parts is a secret's word (`DB_PASSWORD`, `dbPassword`,
/// `AWS_SECRET_ACCESS_KEY`) or ends in a long one (`PGPASSWORD`), never by a short word inside another (`MONKEY`,
/// `PASSAGE`). `PWD` alone is the folder a shell is in; `MYSQL_PWD` is a password.
#[must_use]
pub fn secret_name(name: &str) -> bool {
    if name == "PWD" {
        return false;
    }
    let mut parts = String::new();
    let mut before = ' ';
    for c in name.chars() {
        // `dbPassword` is two words, `PASSWORD` is one.
        if before.is_lowercase() && c.is_uppercase() {
            parts.push('_');
        }
        parts.push(c.to_ascii_uppercase());
        before = c;
    }
    parts
        .split(['_', '-', '.'])
        .any(|part| PARTS.contains(&part) || ENDS.iter().any(|e| part.ends_with(e)))
}

/// Whether `name=value` of an environment is a setting whose name may be said. What a file brings there may be a bare address or
/// the last line of a key, and then the secret stands before the `=`. An image may have `discovery.type`.
pub(crate) fn is_setting(name: &str, value: &str) -> bool {
    doze_os::dotenv::may_be_said(&name.replace(['.', '-'], "_"), value)
}

/// Whether `value` is a key or a token by its own looks, whatever its name.
fn secret_value(value: &str) -> bool {
    let signed = value.starts_with("eyJ") && value.split('.').count() == 3;
    signed || STARTS.iter().any(|s| value.starts_with(s)) || value.contains("PRIVATE KEY-----")
}

/// What a value called `name` shows while it is hidden: nothing of it, or `value` with the secrets in it masked.
pub(crate) fn masked(name: &str, value: &str) -> String {
    match secret_name(name) || secret_value(value) {
        true if !value.is_empty() => MASK.to_owned(),
        _ => masked_text(value),
    }
}

/// `text` with every secret in it masked.
pub(crate) fn masked_text(text: &str) -> String {
    words(&named(&addresses(text)))
}

/// What stands before the host in `authority`, and how much of it is the user's name to be shown.
fn user_and_secret(authority: &str, web: bool) -> Option<(usize, usize)> {
    let at = authority.rfind('@')?;
    let colon = authority.get(..at)?.find(':');
    match (web, colon) {
        // `https://token@host`, `https://token:x-oauth-basic@host`: the name may be the secret.
        (true, _) => Some((0, at)),
        (false, Some(colon)) => Some((colon + 1, at)),
        (false, None) => None,
    }
}

/// `text` with the password of every address in it masked (`postgres://app:s3cret@db/app` →
/// `postgres://app:••••••••@db/app`).
fn addresses(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once("://") {
        out.push_str(before);
        out.push_str("://");
        let scheme = before.rsplit(|c: char| !c.is_alphanumeric()).next();
        let web = scheme.is_some_and(|s| matches!(s, "http" | "https"));
        let whole = after.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\''));
        let whole = after.get(..whole.unwrap_or(after.len())).unwrap_or(after);
        let host = whole.find(['/', '?', '#']).unwrap_or(whole.len());
        let authority = whole.get(..host).unwrap_or(whole);
        // A password may hold a `/` that nobody wrote as `%2F`: what stands behind the colon is no port then.
        let port = authority.rsplit(':').next().unwrap_or_default();
        let odd = authority.contains(':') && !port.chars().all(|c| c.is_ascii_digit());
        let up_to = match authority.contains('@') || !odd {
            true => authority,
            false => whole,
        };
        rest = after;
        if let Some((from, to)) = user_and_secret(up_to, web) {
            out.push_str(after.get(..from).unwrap_or_default());
            if to > from {
                out.push_str(MASK);
            }
            // The next address may begin right behind this one's host: `redis://a:x@h1,redis://b:y@h2`.
            rest = after.get(to..).unwrap_or_default();
        }
    }
    out + rest
}

/// Where the value ends that `text` begins with: at its closing quote, or where the next thing begins. `line`: only
/// with the line, as a header's does.
fn value_end(text: &str, line: bool) -> usize {
    let open = text.trim_start_matches('\\');
    let slashes = text.len() - open.len();
    let quote = open.chars().next().filter(|c| matches!(c, '"' | '\''));
    let Some(quote) = quote else {
        let ends = |c: char| match line {
            true => matches!(c, '\n' | '"' | '\''),
            false => c.is_whitespace() || matches!(c, ';' | '&' | ','),
        };
        return text.find(ends).unwrap_or(text.len());
    };
    // A quote inside the value has one slash more than the one that ends it.
    let mut before = 0;
    for (at, c) in text.char_indices().skip(slashes + 1) {
        if c == quote && before <= slashes {
            return at + 1;
        }
        before = if c == '\\' { before + 1 } else { 0 };
    }
    text.len()
}

/// `text` with what is given in it under a secret's name masked, as a database's settings, a header or a piece of JSON do
/// (`Server=db;Password=s3cret;Encrypt=no` → `Server=db;Password=••••••••;Encrypt=no`).
fn named(text: &str) -> String {
    let in_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let between = |c: char| matches!(c, ' ' | '\t' | '"' | '\'' | '\\');
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(['=', ':']) {
        let (before, after) = rest.split_at(at);
        let (sign, after) = after.split_at(1);
        out.push_str(before);
        out.push_str(sign);
        rest = after;
        let label = before.trim_end_matches(between);
        let name = label.rsplit(|c| !in_name(c)).next().unwrap_or_default();
        if !secret_name(name) && !name.eq_ignore_ascii_case("pwd") {
            continue;
        }
        let value = after.trim_start_matches([' ', '\t']);
        let line = name.to_ascii_uppercase().ends_with("AUTHORIZATION");
        let end = value_end(value, line);
        if end > 0 {
            out.push_str(after.strip_suffix(value).unwrap_or_default());
            out.push_str(MASK);
            rest = value.get(end..).unwrap_or_default();
        }
    }
    out + rest
}

/// Whether the word behind `before` is a secret: `--password`, `Bearer`.
fn announces(before: &str) -> bool {
    let flag = before.trim_start_matches(['"', '\'']);
    let name = flag.trim_start_matches('-');
    let is_flag = name.len() < flag.len() && !name.contains(['=', ':']);
    (is_flag && secret_name(name)) || name.eq_ignore_ascii_case("bearer") || name == "Basic"
}

/// `user:s3cret@tcp(db)/app`: an address without a scheme.
fn bare_address(word: &str) -> Option<String> {
    let colon = word.find(':')? + 1;
    let host = word.find(['/', '(']).unwrap_or(word.len());
    let at = word.get(..host).and_then(|w| w.rfind('@'));
    let at = at.or_else(|| word.find('@')).filter(|at| *at > colon)?;
    let (head, tail) = (word.get(..colon)?, word.get(at..)?);
    // `nginx:1.29@sha256:…` is an image.
    (!word.contains("://") && !tail.starts_with("@sha256:")).then(|| format!("{head}{MASK}{tail}"))
}

/// Whether `word` is a client of MySQL or MariaDB: they alone take a password written against its flag (`-ps3cret`), which is a
/// port with others (`psql -p5432`).
fn is_mysql(word: &str) -> bool {
    let word = word.trim_start_matches(['"', '\'', '(']);
    let program = word.rsplit('/').next().unwrap_or_default();
    ["mysql", "mariadb"].iter().any(|p| program.starts_with(p))
}

/// The flag in `word` that such a client's password is written against.
fn flag_with_password(word: &str) -> Option<&str> {
    let bare = word.trim_start_matches(['"', '\'']);
    let value = bare.strip_prefix("-p")?;
    word.get(..word.len() - value.len())
        .filter(|_| !value.is_empty())
}

/// `text` with each word masked that is a secret by itself, by the word before it, or in part.
fn words(text: &str) -> String {
    let mut out = String::new();
    let mut before = "";
    let mut mysql = false;
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let space = piece.get(word.len()..).unwrap_or_default();
        if announces(before) && !word.is_empty() && !word.starts_with('-') {
            out.push_str(MASK);
        } else if let Some(flag) = flag_with_password(word).filter(|_| mysql) {
            out.push_str(flag);
            out.push_str(MASK);
        } else if let Some(address) = bare_address(word) {
            out.push_str(&address);
        } else {
            let joins = |c: char| matches!(c, '=' | ':' | ',' | ';' | '&' | '"' | '\'' | '(' | ')');
            for part in word.split_inclusive(joins) {
                let bare = part.trim_end_matches(joins);
                let end = part.get(bare.len()..).unwrap_or_default();
                out.push_str(if secret_value(bare) { MASK } else { bare });
                out.push_str(end);
            }
        }
        out.push_str(space);
        mysql |= is_mysql(word);
        if !word.is_empty() {
            before = word;
        }
    }
    out
}

/// One of a list's strings: `NAME=value` and `--password=value` are masked to their end, whatever is in them.
fn item(text: &str) -> String {
    match text.split_once('=') {
        Some((name, value)) if !name.contains(|c: char| c.is_whitespace() || c == ':') => {
            format!("{name}={}", masked(name, value))
        }
        _ if secret_value(text) => MASK.to_owned(),
        _ => masked_text(text),
    }
}

/// An environment's lines: one that is no setting is masked whole.
fn environment(lines: Vec<Value>) -> Value {
    let hide = |v: Value| match v {
        Value::String(line) => Value::String(match line.split_once('=') {
            Some((name, value)) if !is_setting(name, value) => MASK.to_owned(),
            _ => item(&line),
        }),
        other => hidden(other),
    };
    Value::Array(lines.into_iter().map(hide).collect())
}

/// A document with every secret in it masked: under its fields' names, in its labels, in a command's arguments.
#[must_use]
pub fn hidden(document: Value) -> Value {
    match document {
        Value::String(s) => Value::String(masked_text(&s)),
        Value::Object(fields) => {
            let hide = |(name, v): (String, Value)| {
                let v = match v {
                    Value::String(s) => Value::String(masked(&name, &s)),
                    Value::Array(lines) if name == "env" => environment(lines),
                    other => hidden(other),
                };
                (name, v)
            };
            Value::Object(fields.into_iter().map(hide).collect())
        }
        Value::Array(items) => {
            let (mut told, mut mysql) = (false, false);
            let hide = |v: Value| {
                let Value::String(s) = v else {
                    return hidden(v);
                };
                // `--requirepass`, and then the password as an argument of its own.
                let secret = std::mem::replace(&mut told, announces(&s));
                let flag = flag_with_password(&s).filter(|_| mysql);
                let shown = match flag {
                    Some(flag) => format!("{flag}{MASK}"),
                    None if secret && !s.starts_with('-') => MASK.to_owned(),
                    None => item(&s),
                };
                mysql |= is_mysql(&s);
                Value::String(shown)
            };
            Value::Array(items.into_iter().map(hide).collect())
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
