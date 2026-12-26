//! `protocol = "tcp" | "udp" | "both"` on an `app`, a `service` and a `container`, beside `port`: what doze carries
//! to it on that port (docs/port/names/reachability.md, "Declaring a UDP port"). TCP when unset. A module's listeners
//! say their own (module protocol minor 5).

use crate::body::{Body, attrs_schema};
use crate::error::{At, Result as LoadResult, diag_error, pos_err};
use crate::load::{Loader, Probes, Runnable};
use crate::model::{ContainerDecl, Kind, Transport, title};
use doze_hcl::value::quote::go_quote;

/// The argument's name.
pub const WORD: &str = "protocol";

/// The transport `word` names for a block of `kind`, `what` saying which block; unset (empty) is TCP.
pub(crate) fn parse(word: &str, kind: Kind, what: &str) -> Result<Transport, String> {
    if kind == Kind::Module && !word.is_empty() {
        return Err(format!(
            "{what}: `{WORD}` is for an app, a service or a container; a module says what each of its listeners carries"
        ));
    }
    if word.is_empty() {
        return Ok(Transport::Tcp);
    }
    Transport::from_word(word).ok_or_else(|| {
        format!(
            "{what}: {WORD} = {}: want \"tcp\", \"udp\" or \"both\"",
            go_quote(word)
        )
    })
}

impl<'a> Loader<'a, '_> {
    /// A service's or a container's `protocol`, read where its port is (TCP when unset).
    pub(crate) fn protocol_attr(
        &self,
        body: &Body<'a>,
        run: &Runnable<'a>,
        name: &str,
    ) -> LoadResult<Transport> {
        let w = WORD;
        let (head, _, _) = body.partial_content(&attrs_schema(&[w]));
        let Some(a) = head.attr(w) else {
            return Ok(Transport::Tcp);
        };
        let word = self
            .in_ctx(run.stamp.as_ref(), Probes::No, |ctx| {
                crate::eval::decode_string(a, ctx)
            })
            .map_err(|ds| diag_error(self.files, ds))?;
        let what = title(run.kind, "", name);
        parse(&word, run.kind, &what)
            .map_err(|e| pos_err(self.files, &At::new(a.file, a.range), e, ""))
    }

    /// A container block's declaration: its port inside, the host port it is reached on, and what the port carries. `named` is
    /// whether it is to have a name: the stack is to have names, or it is shared.
    pub(crate) fn container_decl(
        &mut self,
        body: &Body<'a>,
        run: &Runnable<'a>,
        name: String,
        named: bool,
    ) -> LoadResult<ContainerDecl> {
        let inside = self.service_port(body, run, &name)?;
        let host = self.port_attr(body, run, &name, crate::container::words::HOST_PORT)?;
        let protocol = self.protocol_attr(body, run, &name)?;
        let port = if host > 0 { host } else { inside };
        let main = crate::container_ports::Main { inside, port };
        Ok(ContainerDecl {
            url: self.url_attr(body, run, &name, port)?,
            ports: self.container_ports(body, run, (&name, main), named)?,
            port_addresses: Default::default(),
            port,
            host_port: host > 0,
            inside,
            protocol,
            name,
            shared: None,
            address: String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_refusals() {
        assert_eq!(parse("", Kind::App, "app \"a\""), Ok(Transport::Tcp));
        assert_eq!(parse("udp", Kind::Service, "s"), Ok(Transport::Udp));
        assert_eq!(parse("both", Kind::Container, "c"), Ok(Transport::Both));
        assert_eq!(
            parse("quic", Kind::App, "app \"a\""),
            Err("app \"a\": protocol = \"quic\": want \"tcp\", \"udp\" or \"both\"".into())
        );
        assert!(
            parse("udp", Kind::Module, "m")
                .unwrap_err()
                .contains("a module says")
        );
        assert_eq!(parse("", Kind::Module, "m"), Ok(Transport::Tcp));
    }
}
