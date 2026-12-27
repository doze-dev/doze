//! An image that there is not for the platform asked for, but for another: the engine's words for it are
//! `doze_oci::Error::NoPlatform`'s, and say which there are.

use doze_containers_proto::control::Platform;

/// The platform to ask for instead, out of why a pull failed: the first that a container can be asked to run as. `None`:
/// it failed for something else, or there is none.
#[must_use]
pub fn instead(why: &str) -> Option<Platform> {
    let (_, there) = why.split_once("; there are images for ")?;
    there
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|p| p.parse::<Platform>().ok())
        .find(|p| p.os == "linux" && matches!(p.arch.as_str(), "amd64" | "arm64"))
        .map(|p| Platform::new(&p.os, &p.arch, ""))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_platforms_there_are_are_read_out_of_the_refusal() {
        let of = |there: &str| {
            let why = format!("pulling x: no image for linux/arm64; there are images for {there}");
            instead(&why).map(|p| p.to_string())
        };
        assert_eq!(of("linux/amd64").as_deref(), Some("linux/amd64"));
        assert_eq!(
            of("unknown/unknown, linux/arm/v7, linux/amd64").as_deref(),
            Some("linux/amd64")
        );
        assert_eq!(of("windows/amd64, linux/s390x"), None);
        assert_eq!(of(""), None);
        assert_eq!(instead("the registry answered 404"), None);
    }
}
