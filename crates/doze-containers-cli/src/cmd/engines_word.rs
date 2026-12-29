//! The sentences that the engine writes among a program's output, each in its exact shape (`streams.rs`, `engine/cutoff.rs`,
//! `engine/output.rs` and `logs.rs` of the engine). A program may write what looks like them, so anything else is the program's.
//! They are only recognised here: whatever is written is shown.

const SAYS: &str = "doze-containers: ";

/// What the engine says when it is only the stream that has gone.
const BROKE: [&str; 2] = [
    "the connection to the program broke, and the rest of its output is missing here",
    "your input broke off, and the program has only a part of it",
];

/// The line after the reason, when the virtual machine has gone.
const PERHAPS: &str = "doze: perhaps the last bytes of output are missing here.";

/// What comes after "N bytes of output are missing here. ".
const BYTES: [&str; 2] = [
    "The engine had taken them from the container, and lost them before they were written down.",
    "They were printed while no engine ran, and only the last 1 MiB is kept then.",
];
/// The disk's own words come after it.
const DISK: &str = "They could not be written to the disk: ";
/// What comes after "about N.N MB of output are missing here. ".
const FAST: &str =
    "They were printed faster than they were read, and a log keeps only its newest lines.";

/// Why the stream broke, if `body`, the last piece of standard error, is the engine saying that and nothing else.
pub(super) fn piece(body: &[u8]) -> Option<String> {
    let body = std::str::from_utf8(body).ok()?;
    let fixed = || {
        let said = body.strip_prefix(SAYS)?.strip_suffix('\n')?;
        BROKE.contains(&said).then_some(said)
    };
    let why = fixed().or_else(|| with_reason(body.strip_prefix("\r\n")?.strip_prefix(SAYS)?));
    why.map(str::to_owned)
}

/// The same for the end of a terminal's output, where it comes after the program's.
pub(super) fn end(tail: &[u8]) -> Option<String> {
    let tail = String::from_utf8_lossy(tail);
    let (_, said) = tail.rsplit_once(&format!("\r\n{SAYS}"))?;
    let fixed = said.strip_suffix("\r\n").filter(|s| BROKE.contains(s));
    fixed.or_else(|| with_reason(said)).map(str::to_owned)
}

/// The reason in `<why>`, a new line and [`PERHAPS`].
fn with_reason(said: &str) -> Option<&str> {
    let said = said.strip_suffix("\r\n")?.strip_suffix(PERHAPS)?;
    said.strip_suffix("\r\n").filter(|why| !why.is_empty())
}

/// Whether `line` of a log says that output is missing there. `line` has no time before it; of a long one the beginning will do.
pub(super) fn is_loss(line: &str) -> bool {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line == PERHAPS {
        return true;
    }
    let said = line.strip_prefix("doze: ");
    let Some((amount, why)) = said.and_then(|s| s.split_once(" of output are missing here. "))
    else {
        return false;
    };
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    if let Some(bytes) = amount.strip_suffix(" bytes") {
        return number(bytes) && (BYTES.contains(&why) || why.starts_with(DISK));
    }
    let megabytes = amount
        .strip_prefix("about ")
        .and_then(|a| a.strip_suffix(" MB"));
    let parts = megabytes.and_then(|m| m.split_once('.'));
    parts.is_some_and(|(whole, tenth)| number(whole) && number(tenth)) && why == FAST
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_is_known_by_the_engines_exact_words() {
        for said in BROKE {
            let line = format!("{SAYS}{said}");
            assert_eq!(piece(format!("{line}\n").as_bytes()).as_deref(), Some(said));
            assert_eq!(
                end(format!("$ \r\n{line}\r\n").as_bytes()).as_deref(),
                Some(said)
            );
            // With something before it or after it, or with no end.
            for not in [
                line.clone(),
                format!("x {line}\n"),
                format!("{line}\nmore\n"),
            ] {
                assert_eq!(piece(not.as_bytes()), None, "{not:?}");
            }
            assert_eq!(end(format!("\r\n{line}\r\n$ ").as_bytes()), None);
        }
        for why in ["a panic", "it stopped:\n  no memory"] {
            let both = format!("\r\n{SAYS}{why}\r\n{PERHAPS}\r\n");
            assert_eq!(piece(both.as_bytes()).as_deref(), Some(why));
            assert_eq!(end(format!("$ {both}").as_bytes()).as_deref(), Some(why));
            assert_eq!(piece(format!("{both}more\n").as_bytes()), None);
            assert_eq!(end(format!("{both}more\r\n").as_bytes()), None);
        }
        for own in [
            "listening on /run/x",
            "cannot start\n  because: the disk is full",
        ] {
            assert_eq!(piece(format!("{SAYS}{own}\n").as_bytes()), None);
            assert_eq!(end(format!("\r\n{SAYS}{own}\r\n").as_bytes()), None);
        }
    }

    #[test]
    fn a_loss_is_known_by_the_engines_exact_words() {
        for amount in ["500 bytes", "about 12.3 MB"] {
            let here = format!("doze: {amount} of output are missing here.");
            let whys: &[&str] = match amount.contains("MB") {
                true => &[FAST],
                false => &[
                    BYTES[0],
                    BYTES[1],
                    "They could not be written to the disk: full",
                ],
            };
            for why in whys {
                assert!(is_loss(&format!("{here} {why}\r\n")), "{why}");
                assert!(!is_loss(&format!("it said: {here} {why}\n")), "{why}");
            }
            for own in ["\n", "", " Look elsewhere.\n"] {
                assert!(!is_loss(&format!("{here}{own}")), "{own:?}");
            }
        }
        assert!(is_loss(&format!("{PERHAPS}\n")) && !is_loss(&format!("{PERHAPS} Or not.\n")));
        assert!(!is_loss(&format!(
            "doze: some bytes of output are missing here. {}\n",
            BYTES[0]
        )));
    }
}
