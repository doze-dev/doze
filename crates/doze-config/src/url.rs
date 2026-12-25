//! `url` on a `container` and a `service`: how a client reaches the instance, as a template (`url =
//! "postgres://shop:shop@$HOST:$PORT/shop"`). A module answers its own connection string; a container or a service has
//! nobody to answer for it, so its block says it.
//!
//! [`VARIABLES`] are the names a `run` line reads, with the meaning a client has for them: `$HOST` is where the
//! instance is reached (its `.doze` name with names on, 127.0.0.1 with names off) and `$PORT` the port doze holds for
//! it. A name may be written in braces, to end it before a letter or a `_` that follows: `${HOST}`, which doze.hcl spells
//! `$${HOST}`, as a single dollar there starts an expression of its own. `$$` writes a dollar.
//!
//! Only what the block writes is template: a value put in with `${…}` that has a dollar in it is refused, as it would be
//! read for variables (a password `a$PORT`); `urlencode(…)` writes such a value. The template is checked where the block
//! is declared ([`check`]) and filled wherever an address is known ([`at`]): `container.<name>.url` for the blocks that
//! read it, and the daemon's view of the instance.
//!
//! The `url` of a container's `per_stack` is the same template with more variables ([`crate::per_stack::VARIABLES`]).

use crate::body::{Body, attrs_schema};
use crate::error::{At, Result as LoadResult, diag_error, pos_err};
use crate::load::{Loader, Probes, Runnable};
use crate::model::{Ref, title};
use doze_hcl::Value;
use doze_hcl::decode::Attr;
use doze_hcl::eval::Context;
use hcl_edit::expr::Expression;
use hcl_edit::template::Element;
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The argument's name.
pub const WORD: &str = "url";

/// The variables a block's own `url` may name.
pub const VARIABLES: [&str; 2] = ["HOST", "PORT"];

/// One piece of a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part<'t> {
    /// Text as written (`$$` is the text `$`).
    Text(&'t str),
    /// `$NAME` or `${NAME}`, without the dollar and the braces.
    Variable(&'t str),
    /// The `${` of braces with no name in them, or never closed.
    Brace(&'t str),
}

/// Whether `s` can be a variable's name.
fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The pieces of `template`, in order. A dollar starts a variable when a letter or `_` follows it, or a name in braces;
/// `$$` is a dollar; any other dollar is text.
fn parts(template: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(at) = rest.find('$') {
        let (before, after) = rest.split_at(at);
        if !before.is_empty() {
            out.push(Part::Text(before));
        }
        let whole = after;
        let after = after.strip_prefix('$').unwrap_or(after);
        if let Some(inside) = after.strip_prefix('{') {
            let named = inside.split_once('}').filter(|(name, _)| is_name(name));
            if let Some((name, tail)) = named {
                out.push(Part::Variable(name));
                rest = tail;
            } else {
                out.push(Part::Brace(whole.get(..2).unwrap_or_default()));
                rest = inside;
            }
            continue;
        }
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let (name, tail) = after.split_at(end);
        if is_name(name) {
            out.push(Part::Variable(name));
            rest = tail;
        } else {
            out.push(Part::Text("$"));
            rest = after.strip_prefix('$').unwrap_or(after);
        }
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest));
    }
    out
}

/// Why a template is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Nothing written.
    Empty,
    /// No `scheme://` at its start.
    NoScheme,
    /// `$NAME`s that are not among the template's variables, without the dollar, each once.
    Unknown(Vec<String>),
    /// A `${` that no name and `}` follow.
    Braces,
    /// A value put in with `${…}` has a dollar in it.
    Dollar,
}

/// `$HOST and $PORT`, `$HOST, $PORT and $STACK`, for the messages.
fn listed(variables: &[&str]) -> String {
    let all: Vec<String> = variables.iter().map(|v| format!("${v}")).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

impl Refused {
    /// What is wrong, and what to write; `variables` are the ones the template may name. `quote` is whether the unknown
    /// names may be said: a template that is not written out in the block may hold a secret, and a `$` in a password reads
    /// as a name.
    #[must_use]
    pub fn words(&self, variables: &[&str], quote: bool) -> (String, String) {
        let example = format!(
            "write how a client reaches it, for example {WORD} = \"postgres://user:password@$HOST:$PORT/name\""
        );
        match self {
            Refused::Empty => (format!("{WORD} must not be empty"), example),
            Refused::NoScheme => (
                format!(
                    "{WORD} needs a scheme: it starts with what the client speaks, as in redis://"
                ),
                example,
            ),
            Refused::Braces => (
                format!("{WORD} has a ${{ with no variable's name and }} after it"),
                format!(
                    "the variables of {WORD} are {}, in braces or not; write $$ for a dollar that is not a variable's",
                    listed(variables)
                ),
            ),
            Refused::Dollar => (
                format!(
                    "{WORD} is given a value with a dollar in it, which {WORD} would read as a variable's"
                ),
                format!(
                    "put a password in with urlencode(…), as in ${{urlencode(var.password)}}; write {} in the {WORD} itself",
                    listed(variables)
                ),
            ),
            Refused::Unknown(names) => {
                let which = if quote {
                    names
                        .iter()
                        .map(|n| format!("${n}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                } else {
                    "a name after a dollar".to_owned()
                };
                (
                    format!("{WORD} reads {which}, which {WORD} does not have"),
                    format!(
                        "the variables of {WORD} are {}; write $$ for a dollar that is not a variable's{}",
                        listed(variables),
                        if quote {
                            ""
                        } else {
                            ", and urlencode(…) around a password"
                        }
                    ),
                )
            }
        }
    }
}

/// Whether `template` can be filled: something written, a scheme first, no variable but `variables`.
pub fn check(template: &str, variables: &[&str]) -> Result<(), Refused> {
    if template.trim().is_empty() {
        return Err(Refused::Empty);
    }
    if scheme(template).is_none() {
        return Err(Refused::NoScheme);
    }
    let pieces = parts(template);
    if pieces.iter().any(|p| matches!(p, Part::Brace(_))) {
        return Err(Refused::Braces);
    }
    let mut unknown: Vec<String> = Vec::new();
    for p in pieces {
        if let Part::Variable(name) = p
            && !variables.contains(&name)
            && !unknown.iter().any(|u| u == name)
        {
            unknown.push(name.to_owned());
        }
    }
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(Refused::Unknown(unknown))
    }
}

/// Whether `template` reads the variable `name` (`HOST`, without a dollar), in braces or not: the one answer to that
/// question, as only this module knows what a variable looks like in a template.
#[must_use]
pub fn reads(template: &str, name: &str) -> bool {
    parts(template).contains(&Part::Variable(name))
}

/// Whether `template` says the instance is where doze has it: `$HOST` is in it. The port may be left to the scheme
/// (`http://$HOST/`).
#[must_use]
pub fn names_the_host(template: &str) -> bool {
    reads(template, "HOST")
}

/// `template` for an instance reached at `host` and `port`. An IPv6 host is written in brackets, as a URL has it. A
/// variable [`check`] would refuse is left in the text.
#[must_use]
pub fn fill(template: &str, host: &str, port: &str) -> String {
    fill_more(template, host, port, |_| None)
}

/// [`fill`], with the other variables `more` has a value for.
pub(crate) fn fill_more<'v>(
    template: &str,
    host: &'v str,
    port: &'v str,
    more: impl Fn(&str) -> Option<Cow<'v, str>>,
) -> String {
    let mut out = String::with_capacity(template.len() + host.len());
    for p in parts(template) {
        let name = match p {
            Part::Text(t) | Part::Brace(t) => {
                out.push_str(t);
                continue;
            }
            Part::Variable(name) => name,
        };
        let value = match name {
            "HOST" if host.contains(':') => Some(Cow::Owned(format!("[{host}]"))),
            "HOST" => Some(Cow::Borrowed(host)),
            "PORT" => Some(Cow::Borrowed(port)),
            other => more(other),
        };
        if let Some(value) = value {
            out.push_str(&value);
        } else {
            // In braces, so that what follows it is not read as part of the name.
            out.push_str("${");
            out.push_str(name);
            out.push('}');
        }
    }
    out
}

/// [`fill`] for an instance reached at `address` (`db.shop.doze:5432`, `127.0.0.1:5432`, `[::1]:5432`); empty when
/// the address has no host and port to give (a socket, nothing).
#[must_use]
pub fn at(template: &str, address: &str) -> String {
    match reached_at(address) {
        Some((host, port)) if !template.is_empty() => fill(template, &host, &port),
        _ => String::new(),
    }
}

/// The host and the port of an address that has both.
pub(crate) fn reached_at(address: &str) -> Option<(String, String)> {
    crate::attrs::split_host_port(address).filter(|(_, port)| port.parse::<u16>().is_ok())
}

/// What a URL speaks: the word before its first colon (`postgres`, `redis`, `jdbc`), in lower case. `None` when it
/// does not start `scheme://` (`db.shop.doze:5432` is an address, not a URL).
#[must_use]
pub fn scheme(url: &str) -> Option<String> {
    let (head, _) = url.split_once("://")?;
    let ok = head.starts_with(|c: char| c.is_ascii_alphabetic())
        && head
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-' | ':'));
    let first = head.split(':').next().filter(|s| !s.is_empty())?;
    ok.then(|| first.to_ascii_lowercase())
}

/// Whether a URL is one a browser opens.
#[must_use]
pub fn is_web(url: &str) -> bool {
    matches!(scheme(url).as_deref(), Some("http" | "https"))
}

/// Whether `a` writes text around a `${…}` whose value has a dollar in it. A `${…}` that is all of it is the
/// template, written elsewhere.
fn puts_in_a_dollar(a: &Attr<'_>, ctx: &Context<'_>) -> bool {
    let template = match a.expr {
        Expression::StringTemplate(t) => t,
        Expression::HeredocTemplate(h) => &h.template,
        _ => return false,
    };
    template.iter().nth(1).is_some()
        && template.iter().any(|part| match part {
            Element::Interpolation(i) => crate::eval::eval_expr(&i.expr, a.src, a.file, ctx)
                .0
                .as_str()
                .is_some_and(|s| s.contains('$')),
            _ => false,
        })
}

impl<'a> Loader<'a, '_> {
    /// A service's or a container's `url` template, read where its port is (its references need it before any block
    /// is decoded); empty when the block has none. `port` is the block's: without one there is no address to fill in.
    pub(crate) fn url_attr(
        &mut self,
        body: &Body<'a>,
        run: &Runnable<'a>,
        name: &str,
        port: u16,
    ) -> LoadResult<String> {
        let (head, _, _) = body.partial_content(&attrs_schema(&[WORD]));
        let Some(a) = head.attr(WORD) else {
            return Ok(String::new());
        };
        let block = Ref {
            kind: run.kind,
            name: name.to_owned(),
        };
        self.secrets.note_url(block, a);
        let what = title(run.kind, "", name);
        let at = At::new(a.file, a.range);
        let reads = crate::refs::variables(a.expr, a.src);
        if reads.iter().any(|t| crate::kinds::is_kind(&t.root)) {
            return Err(pos_err(
                self.files,
                &at,
                format!("{what}: {WORD} cannot read another block"),
                format!(
                    "it is read before any block is; write its own address with {}",
                    listed(&VARIABLES)
                ),
            ));
        }
        let template = self.url_template(a, run.stamp.as_ref(), &what, &VARIABLES)?;
        if port == 0 {
            return Err(pos_err(
                self.files,
                &at,
                format!("{what}: {WORD} needs a `port`: there is no address to reach it at"),
                format!("give {what} a port = …, or take {WORD} out"),
            ));
        }
        Ok(template)
    }

    /// The template `a` writes, refused where it cannot be filled with `variables`; `what` is the block's title, for
    /// the messages.
    pub(crate) fn url_template(
        &self,
        a: &Attr<'a>,
        stamp: Option<&BTreeMap<String, Value>>,
        what: &str,
        variables: &[&str],
    ) -> LoadResult<String> {
        let (template, dollar) = self
            .in_ctx(stamp, Probes::No, |ctx| {
                crate::eval::decode_string(a, ctx).map(|t| (t, puts_in_a_dollar(a, ctx)))
            })
            .map_err(|ds| diag_error(self.files, ds))?;
        let checked = if dollar {
            Err(Refused::Dollar)
        } else {
            check(&template, variables)
        };
        checked.map(|()| template).map_err(|r| {
            // Anything but text written out in the block may be a secret: a variable's value, a function's (`env(…)`).
            let written = matches!(a.expr, Expression::String(_));
            let (summary, detail) = r.words(variables, written);
            pos_err(
                self.files,
                &At::new(a.file, a.range),
                format!("{what}: {summary}"),
                detail,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_is_filled_with_where_the_instance_is_reached() {
        let t = "postgres://shop:shop@$HOST:$PORT/shop";
        assert_eq!(
            at(t, "db.shop.doze:5432"),
            "postgres://shop:shop@db.shop.doze:5432/shop"
        );
        assert_eq!(
            at(t, "127.0.0.1:15432"),
            "postgres://shop:shop@127.0.0.1:15432/shop"
        );
        assert_eq!(
            at("redis://$HOST:$PORT", "[::1]:6379"),
            "redis://[::1]:6379"
        );
        // A variable beside text that could be part of a name ends where the name does.
        assert_eq!(fill("x://$HOST.local:$PORT/", "h", "1"), "x://h.local:1/");
        // Nothing to fill in, or nowhere to be: no URL, never a half-filled one.
        assert_eq!(at("", "db.shop.doze:5432"), "");
        assert_eq!(at(t, ""), "");
        assert_eq!(at(t, "unix:/tmp/a.sock"), "");
    }

    #[test]
    fn a_name_in_braces_ends_where_they_do() {
        assert_eq!(fill("x://${HOST}_a:${PORT}/$HOST", "h", "1"), "x://h_a:1/h");
        // Without them the name runs on.
        assert_eq!(
            check("x://$HOST_a", &VARIABLES),
            Err(Refused::Unknown(vec!["HOST_a".into()]))
        );
        assert_eq!(check("x://${HOST}_a", &VARIABLES), Ok(()));
        assert_eq!(
            check("x://$HOST/${DB}", &VARIABLES),
            Err(Refused::Unknown(vec!["DB".into()]))
        );
        assert!(reads("x://${HOST}_a", "HOST") && !reads("x://$HOST_a", "HOST"));
        assert!(!reads("x://$$HOST", "HOST"));
        for open in ["x://${HOST", "x://${}", "x://${a-b}", "x://${ HOST }"] {
            assert_eq!(check(open, &VARIABLES), Err(Refused::Braces), "{open}");
            assert_eq!(fill(open, "h", "1"), open, "left as it is");
        }
        let (summary, detail) = Refused::Braces.words(&VARIABLES, true);
        assert_eq!(
            summary,
            "url has a ${ with no variable's name and } after it"
        );
        assert!(detail.contains("$HOST and $PORT"), "{detail}");
    }

    #[test]
    fn a_dollar_that_is_no_variable_is_text() {
        assert_eq!(fill("x://u:pa$$word@$HOST", "h", "1"), "x://u:pa$word@h");
        assert_eq!(fill("x://u:5$@$HOST:$PORT", "h", "1"), "x://u:5$@h:1");
        assert_eq!(fill("x://u:$1@$HOST", "h", "1"), "x://u:$1@h");
        assert_eq!(check("x://u:pa$$word@$HOST:$PORT", &VARIABLES), Ok(()));
        // A filled value is never read again for variables.
        assert_eq!(fill("x://$HOST", "$PORT", "1"), "x://$PORT");
    }

    #[test]
    fn what_is_refused_and_what_it_says() {
        assert_eq!(check("", &VARIABLES), Err(Refused::Empty));
        assert_eq!(check("  ", &VARIABLES), Err(Refused::Empty));
        for bare in [
            "$HOST:$PORT",
            "db.shop.doze:5432",
            "localhost",
            "://x",
            "5x://h",
        ] {
            assert_eq!(check(bare, &VARIABLES), Err(Refused::NoScheme), "{bare}");
        }
        assert_eq!(
            check("redis://$HOSTNAME:$PORT/$DB/$DB", &VARIABLES),
            Err(Refused::Unknown(vec!["HOSTNAME".into(), "DB".into()]))
        );
        assert_eq!(
            check("redis://$host:$PORT", &VARIABLES),
            Err(Refused::Unknown(vec!["host".into()]))
        );
        let (summary, detail) = Refused::Unknown(vec!["DATA".into()]).words(&VARIABLES, true);
        assert_eq!(summary, "url reads $DATA, which url does not have");
        assert!(detail.contains("$HOST and $PORT"), "{detail}");
        let (summary, _) = Refused::Unknown(vec!["Secret".into()]).words(&VARIABLES, false);
        assert!(!summary.contains("Secret"), "{summary}");
        for ok in [
            "postgres://$HOST:$PORT/db",
            "jdbc:postgresql://$HOST:$PORT/db",
            "amqp://h",
        ] {
            assert_eq!(check(ok, &VARIABLES), Ok(()), "{ok}");
        }
    }

    #[test]
    fn a_scheme_is_the_first_word_in_lower_case() {
        assert_eq!(scheme("Postgres://h").as_deref(), Some("postgres"));
        assert_eq!(scheme("jdbc:postgresql://h/db").as_deref(), Some("jdbc"));
        assert_eq!(scheme("events.shop.doze:9092"), None);
        assert_eq!(scheme(""), None);
        assert!(is_web("http://h") && is_web("HTTPS://h"));
        assert!(!is_web("postgres://h") && !is_web("h:80"));
    }
}
