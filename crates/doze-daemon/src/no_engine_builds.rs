//! What a module that asks doze for an engine build is told. The module protocol has the two calls (`fetch.resolve_major`,
//! `fetch.ensure`), and an old release of a module may still make them; doze serves no builds now.

use doze_module_host::{BoxFuture, Downloads};
use doze_module_proto::msg::error::{Error, ErrorKind};
use doze_module_proto::msg::run::{Ensure, Ensured};

/// The host's download service, which has nothing to give: a module brings its engine with it, and a database is a container.
#[derive(Debug, Clone, Copy)]
pub struct NoEngineBuilds;

fn none(what: &str) -> Error {
    Error::new(
        ErrorKind::Unsupported,
        format!(
            "doze downloads no engines, so there is no {what}: databases run as containers now ({})",
            doze_config::kinds::RECIPES
        ),
    )
}

impl Downloads for NoEngineBuilds {
    fn resolve_major<'a>(
        &'a self,
        engine: &'a str,
        major: &'a str,
    ) -> BoxFuture<'a, Result<String, Error>> {
        Box::pin(async move { Err(none(&format!("{engine} {major}"))) })
    }

    fn ensure<'a>(&'a self, req: &'a Ensure) -> BoxFuture<'a, Result<Ensured, Error>> {
        Box::pin(async move { Err(none(&format!("{} {}", req.engine, req.full))) })
    }
}
