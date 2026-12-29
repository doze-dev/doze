//! Why a pull failed, where the engine passes on a registry's or the system's own words: that the registry has no such
//! tag, or that there is no such registry.

use crate::problem::{Problem, codes};

/// The registry `image` names; `None` for Docker Hub, which is not written.
fn host(image: &str) -> Option<&str> {
    let (first, _) = image.split_once('/')?;
    let named = first.contains(['.', ':']) || first == "localhost";
    (named && first != "docker.io").then_some(first)
}

/// `said` in a person's words, for the pull of `image`; `None` where the engine's are good.
#[must_use]
pub fn refused(image: &str, said: &str) -> Option<Problem> {
    let at = host(image);
    // The registry's own code for it.
    if said.contains("MANIFEST_UNKNOWN") {
        let place = at.unwrap_or("Docker Hub");
        return Some(
            Problem::new(
                codes::ENGINE_NO_SUCH,
                format!("there is no {image} on {place}"),
            )
            .fix("look at the name and the tag"),
        );
    }
    if !said.contains("failed to lookup address") {
        return None;
    }
    let p = match at {
        Some(at) => Problem::new(
            codes::ENGINE_MACHINE,
            format!("no address was found for the registry {at}"),
        )
        .fix("look at its name, and whether this machine is online"),
        None => Problem::new(codes::ENGINE_MACHINE, "no address was found for Docker Hub")
            .fix("look whether this machine is online"),
    };
    Some(p)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_missing_tag_and_a_missing_registry_are_said_as_that() {
        let gone = "the registry answered 404 MANIFEST_UNKNOWN: manifest unknown";
        let of = |image: &str, said: &str| refused(image, said).map(|p| (p.message, p.code.exit));
        assert_eq!(
            of("alpine:nosuchtag", gone).unwrap(),
            ("there is no alpine:nosuchtag on Docker Hub".into(), 4)
        );
        assert_eq!(
            of("ghcr.io/me/web:2", gone).unwrap().0,
            "there is no ghcr.io/me/web:2 on ghcr.io"
        );
        let dns = "io: failed to lookup address information: nodename nor servname provided, or not known";
        assert_eq!(
            of("nosuch.invalid/x", dns).unwrap(),
            (
                "no address was found for the registry nosuch.invalid".into(),
                10
            )
        );
        assert_eq!(
            of("me/web", dns).unwrap().0,
            "no address was found for Docker Hub"
        );
        assert_eq!(
            of("x", "docker.io wants a login, or has no such repository"),
            None
        );
    }
}
