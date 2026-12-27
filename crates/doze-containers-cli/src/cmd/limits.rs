//! `run`'s `--memory` and `--cpus`, as Docker's CLI reads them. Whether a limit is one a container can have (at least
//! 6 MB, no more CPUs than there are) the engine says.

use super::request::wrong;
use doze_containers_view::problem::Problem;

/// A decimal number of things that have `each` parts: `1.5` of 1024 is 1536. `None`: it is no number, or too large.
fn parts(number: &str, each: u64) -> Option<i64> {
    let (whole, rest) = number.split_once('.').unwrap_or((number, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.len() + rest.len() == 0 || !digits(whole) || !digits(rest) {
        return None;
    }
    // Past nine digits nothing is left of a part.
    let rest = rest.get(..9).unwrap_or(rest);
    let of = 10_u128.pow(u32::try_from(rest.len()).ok()?);
    let number: u128 = format!("{whole}{rest}").parse().ok()?;
    i64::try_from(number.checked_mul(u128::from(each))? / of).ok()
}

/// `512m`, `1.5g`, `2GB`, `64MiB`, or bytes alone.
pub(super) fn memory(text: &str) -> Result<i64, Problem> {
    let lower = text.trim().to_ascii_lowercase();
    let end = lower
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(lower.len());
    let (number, unit) = lower.split_at(end);
    let each = match unit.trim_start() {
        "" | "b" => Some(0),
        "k" | "kb" | "kib" => Some(10),
        "m" | "mb" | "mib" => Some(20),
        "g" | "gb" | "gib" => Some(30),
        "t" | "tb" | "tib" => Some(40),
        _ => None,
    };
    each.and_then(|bits| parts(number, 1 << bits))
        .ok_or_else(|| wrong(format!("--memory {text}: give a size, such as 512m or 2g")))
}

/// `1.5`, in billionths of a CPU.
pub(super) fn cpus(text: &str) -> Result<i64, Problem> {
    parts(text.trim(), 1_000_000_000)
        .ok_or_else(|| wrong(format!("--cpus {text}: give a number, such as 2 or 0.5")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read_as_dockers_cli_reads_it() {
        for (text, bytes) in [
            ("6291456", 6 << 20),
            ("512m", 512 << 20),
            ("512MB", 512 << 20),
            ("64MiB", 64 << 20),
            ("1.5g", 1536 << 20),
            ("2 GB", 2 << 30),
            ("100k", 100 << 10),
            ("7b", 7),
            ("0", 0),
        ] {
            assert_eq!(memory(text).unwrap(), bytes, "{text}");
        }
        for text in ["", "g", ".", "-1", "1x", "1..5g", "1e3", "999999999999t"] {
            let said = memory(text).unwrap_err().message;
            assert!(said.contains("such as 512m"), "{text}: {said}");
        }
    }

    #[test]
    fn cpus_are_a_decimal_number() {
        for (text, nano) in [
            ("2", 2_000_000_000),
            ("0.5", 500_000_000),
            ("1.25", 1_250_000_000),
            (".1", 100_000_000),
        ] {
            assert_eq!(cpus(text).unwrap(), nano, "{text}");
        }
        for text in ["", "two", "-1", "1,5", "all"] {
            assert!(cpus(text).is_err(), "{text}");
        }
    }
}
