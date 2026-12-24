//! `per_stack` on a container of the shared stack (docs/port/containers/stack-block.md, "`per_stack`"): how one stack's
//! part of the container is made, removed and reached. `setup` and `remove` are commands the shared stack's daemon runs
//! inside the container; `url` is a template ([`crate::url`]) with the variables of [`VARIABLES`].
//!
//! The commands are given the same values as environment variables, so they are kept here as written: `$STACK` in one is
//! the shell's to read, and a stack's name can never become a command.

use crate::body::Block;
use crate::error::{At, Result, diag_error, pos_err};
use crate::gohcl::{Spec, Ty, decode_body, opt, req};
use crate::load::{Loader, Probes, Runnable};
use crate::model::{Config, Container};
use std::borrow::Cow;

/// The block's words.
pub mod words {
    pub const BLOCK: &str = "per_stack";
    pub const SETUP: &str = "setup";
    pub const REMOVE: &str = "remove";
}

use words as w;

/// The variables a `per_stack`'s `url` may name: those of a block's own `url`, then the stack's name as a DNS label, its
/// password, and the number no other user of the container has. `setup` and `remove` are given the last three.
pub const VARIABLES: [&str; 5] = ["HOST", "PORT", "STACK", "PASSWORD", "NUMBER"];

static PER_STACK: Spec = Spec {
    attrs: &[
        opt(w::SETUP, Ty::Str),
        opt(w::REMOVE, Ty::Str),
        req(crate::url::WORD, Ty::Expr),
    ],
    blocks: &[],
    remain: false,
};

/// A `per_stack` block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PerStack {
    /// The shell command that makes one stack's part; `None`: there is nothing to make.
    pub setup: Option<String>,
    /// The one that deletes it; `None`: doze cannot delete one stack's part.
    pub remove: Option<String>,
    /// How a stack reaches its part: a template with [`VARIABLES`].
    pub url: String,
}

/// One stack's part of a shared container.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Part<'a> {
    /// The stack's name, as a DNS label.
    pub stack: &'a str,
    pub password: &'a str,
    pub number: u32,
}

/// Without the password.
impl std::fmt::Debug for Part<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("stack", &self.stack)
            .field("number", &self.number)
            .finish_non_exhaustive()
    }
}

impl PerStack {
    /// The URL of `part`, for a container reached at `address`; empty when the address has no host and port to give.
    #[must_use]
    pub fn url_at(&self, address: &str, part: &Part<'_>) -> String {
        let Some((host, port)) = crate::url::reached_at(address) else {
            return String::new();
        };
        crate::url::fill_more(&self.url, &host, &port, |name| match name {
            "STACK" => Some(Cow::Borrowed(part.stack)),
            "PASSWORD" => Some(Cow::Borrowed(part.password)),
            "NUMBER" => Some(Cow::Owned(part.number.to_string())),
            _ => None,
        })
    }
}

impl<'a> Loader<'a, '_> {
    /// The `per_stack` block `b` of the container `r`, put in `c`; `what` is the container's title.
    pub(crate) fn per_stack(
        &self,
        cfg: &Config,
        r: &Runnable<'a>,
        b: &Block<'a>,
        c: &mut Container,
        what: &str,
    ) -> Result<()> {
        let fail = |summary: String, detail: String| pos_err(self.files, &b.def, summary, detail);
        if !cfg.shared && !self.recipes {
            return Err(fail(
                format!(
                    "{what}: per_stack is for a container in the shared stack ({}); this one belongs to {} alone",
                    crate::shares::file(&cfg.shared_dir()),
                    cfg.stack()
                ),
                "remove the block, or move the container there".into(),
            ));
        }
        if c.per_stack.is_some() {
            return Err(fail(
                format!("{what}: per_stack is declared twice"),
                "a container says once how a stack gets its part".into(),
            ));
        }
        let (raw, ds) = self.in_ctx(r.stamp.as_ref(), Probes::No, |ctx| {
            // The commands run inside the container, so an address they read is the one it reaches.
            let vm = crate::container_vm::seen_from_vm(ctx);
            decode_body(&b.body, &ctx.child(vm), &PER_STACK)
        });
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let command = |name: &str| -> Result<Option<String>> {
            let text = raw.str(name);
            if !raw.fields.contains_key(name) {
                return Ok(None);
            }
            if text.trim().is_empty() {
                // An empty `remove` would say that a stack's data was deleted, and leave it.
                return Err(fail(
                    format!("{what}: per_stack: {name} is empty"),
                    format!("write the command {name} runs in the container, or leave {name} out"),
                ));
            }
            Ok(Some(text))
        };
        let (setup, remove) = (command(w::SETUP)?, command(w::REMOVE)?);
        // `url` is required, so it is there once the block has decoded.
        let Some(a) = raw.expr(crate::url::WORD) else {
            return Ok(());
        };
        let titled = format!("{what}: per_stack");
        let url = self.url_template(a, r.stamp.as_ref(), &titled, &VARIABLES)?;
        if cfg.declared_container(&r.name).is_none_or(|d| d.port == 0) {
            return Err(pos_err(
                self.files,
                &At::new(a.file, a.range),
                format!("{titled}: url needs a `port`: there is no address to reach it at"),
                format!("give {what} a port = …"),
            ));
        }
        c.per_stack = Some(PerStack { setup, remove, url });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Part, PerStack};

    #[test]
    fn the_url_is_one_stacks_own() {
        let p = PerStack {
            url: "postgres://$STACK:$PASSWORD@$HOST:$PORT/$STACK?n=$NUMBER".into(),
            ..PerStack::default()
        };
        let part = Part {
            stack: "market",
            password: "0f3c",
            number: 2,
        };
        assert_eq!(
            p.url_at("postgres.shared.doze:5432", &part),
            "postgres://market:0f3c@postgres.shared.doze:5432/market?n=2"
        );
        assert_eq!(
            p.url_at("[::1]:5432", &part),
            "postgres://market:0f3c@[::1]:5432/market?n=2"
        );
        assert_eq!(p.url_at("", &part), "");
        assert!(!format!("{part:?}").contains("0f3c"));
    }
}
