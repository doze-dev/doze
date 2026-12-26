//! A container that was not ready in time because a port of its `port` blocks never listened: its image does not open it,
//! and no longer wait helps.

use crate::diag::{Diagnostic, ids};
use doze_config::Config;

/// `d`, about the start of `name`, with what to do when that is so.
pub(crate) fn told(d: Diagnostic, cfg: Option<&Config>, name: &str) -> Diagnostic {
    if d.id != ids::TOO_SLOW {
        return d;
    }
    let what = cfg.and_then(|c| c.instance(name)).and_then(|i| {
        let blocks: Vec<(&str, u16)> = i
            .ports
            .iter()
            .map(|p| (p.name.as_str(), p.inside))
            .collect();
        fix(&blocks, &d.message)
    });
    match what {
        Some(fix) => d.fix(fix),
        None => d,
    }
}

/// What to do about the first of `blocks` (each its name and the port inside) that `why` says does not listen.
fn fix(blocks: &[(&str, u16)], why: &str) -> Option<String> {
    let (_, missing) = why.rsplit_once(": ")?;
    if !missing.ends_with("not listen") {
        return None;
    }
    let mut numbers = missing.split(|c: char| !c.is_ascii_digit());
    let (name, port) =
        numbers.find_map(|n| blocks.iter().find(|(_, port)| n.parse() == Ok(*port)))?;
    Some(format!(
        "nothing in the image opens port {port}: take port \"{name}\" out of doze.hcl, or use an image that opens it"
    ))
}

#[cfg(test)]
mod tests {
    use super::fix;

    #[test]
    fn only_a_port_block_that_never_listened_is_the_images_fault() {
        let blocks = [("web", 15672)];
        let of = |why: &str| fix(&blocks, why);
        let one = of("queue: queue not ready within 120 s: port 15672 does not listen");
        assert!(
            one.as_deref()
                .is_some_and(|f| f.contains("port 15672") && f.contains("take port \"web\" out")),
            "{one:?}"
        );
        assert!(of("queue not ready within 120 s: ports 5672 and 15672 do not listen").is_some());
        // The main port, another number, and a check of the block's own.
        assert_eq!(
            of("queue not ready within 120 s: port 5672 does not listen"),
            None
        );
        assert_eq!(
            of("queue not ready within 15672 s: port 5672 does not listen"),
            None
        );
        assert_eq!(of("queue not ready within 60 s: exec x exited 15672"), None);
    }
}
