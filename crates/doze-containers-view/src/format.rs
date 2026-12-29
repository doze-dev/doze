//! Figures as Doze Containers writes them: sizes, spans of time, how long a wake took, counts.

/// Bytes in powers of 1024: `0 B`, `512 KB`, `71 MB`, `1.4 GB` (one decimal under ten of a unit).
#[must_use]
pub fn bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    #[allow(clippy::cast_precision_loss)] // WHY: a tenth of a unit is all that is written
    let mut v = b as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let u = UNITS.get(unit).copied().unwrap_or("B");
    if unit == 0 || v >= 10.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // WHY: a rounded, non-negative figure under 1024
        let whole = v.round() as u64;
        format!("{whole} {u}")
    } else {
        format!("{v:.1} {u}")
    }
}

/// How much of a whole there is, with the unit once when both have the same: `41 of 112 MB`, `512 KB of 1.4 GB`.
#[must_use]
pub fn bytes_of(part: u64, whole: u64) -> String {
    let (part, whole) = (bytes(part), bytes(whole));
    let unit = |s: &str| s.split_once(' ').map(|(_, unit)| unit.to_owned());
    match part.split_once(' ') {
        Some((figure, its)) if Some(its) == unit(&whole).as_deref() => {
            format!("{figure} of {whole}")
        }
        _ => format!("{part} of {whole}"),
    }
}

/// Memory held by something that runs, as a stack's row writes it (doze-display's one formatter): `9 MB`,
/// `536 MB`, `1.1 GB`; never a fraction of a megabyte.
#[must_use]
pub fn held(b: u64) -> String {
    if b == 0 {
        return "0 MB".to_owned();
    }
    doze_display::mb(i64::try_from(b).unwrap_or(i64::MAX))
}

/// A span as Doze says one: `41s`, `12m`, `2h14m`, `3d4h` (two units at most).
#[must_use]
pub fn span(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => match (s / 3600, s % 3600 / 60) {
            (h, 0) => format!("{h}h"),
            (h, m) => format!("{h}h{m}m"),
        },
        _ => match (s / 86_400, s % 86_400 / 3600) {
            (d, 0) => format!("{d}d"),
            (d, h) => format!("{d}d{h}h"),
        },
    }
}

/// Seconds with one decimal under ten (`0.4 s`), whole above (`12 s`): how long a wake usually takes.
#[must_use]
pub fn seconds(ms: u64) -> String {
    if ms < 10_000 {
        #[allow(clippy::cast_precision_loss)] // WHY: under ten thousand
        let s = ms as f64 / 1000.0;
        format!("{s:.1} s")
    } else {
        format!("{} s", ms / 1000)
    }
}

/// How long one thing took: milliseconds under a second (`431 ms`), then [`seconds`] (`1.3 s`).
#[must_use]
pub fn took(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        seconds(ms)
    }
}

/// A countdown as the app writes one: `4:12`, `0:01`, `30:00` (minutes and seconds).
#[must_use]
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// How long ago, in whole days, hours or minutes: `23 days ago`, `1 day ago`, `3 hours ago`, `just now`.
#[must_use]
pub fn ago(ms: u64) -> String {
    let s = ms / 1000;
    let (n, one, many) = match s {
        0..60 => return "just now".to_owned(),
        60..3600 => (s / 60, "minute", "minutes"),
        3600..86_400 => (s / 3600, "hour", "hours"),
        _ => (s / 86_400, "day", "days"),
    };
    format!(
        "{} ago",
        count(usize::try_from(n).unwrap_or(usize::MAX), one, many)
    )
}

/// What a container has received and sent over its network since it started, from a stats sample:
/// `5.3 KB in · 9.1 KB out`. Nothing when the engine does not count (a container with no network of its own).
#[must_use]
pub fn traffic(rx: Option<u64>, tx: Option<u64>) -> Option<String> {
    let (rx, tx) = (rx?, tx?);
    Some(format!("{} in · {} out", bytes(rx), bytes(tx)))
}

/// `n thing` / `n things`.
#[must_use]
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `path` with the person's home written `~` (`~/.doze/containers/run/docker.sock`), when it is under it.
#[must_use]
pub fn tilde(path: &str, home: Option<&str>) -> String {
    match home.filter(|h| !h.is_empty() && *h != "/") {
        Some(h) => match path.strip_prefix(h) {
            Some("") => "~".to_owned(),
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_owned(),
        },
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_and_its_whole_say_a_shared_unit_once() {
        assert_eq!(bytes_of(41 << 20, 112 << 20), "41 of 112 MB");
        assert_eq!(bytes_of(512 << 10, 1_503_238_553), "512 KB of 1.4 GB");
    }

    #[test]
    fn sizes_and_spans_read_as_the_style_guide_says() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(71 << 20), "71 MB");
        assert_eq!(bytes(1_503_238_553), "1.4 GB");
        assert_eq!(held(9 << 20), "9 MB");
        assert_eq!(held(9_856_614), "9 MB");
        assert_eq!(held(1_181_116_006), "1.1 GB");
        assert_eq!(held(0), "0 MB");
        assert_eq!(span(41_000), "41s");
        assert_eq!(span(8_040_000), "2h14m");
        assert_eq!(span(7_200_000), "2h");
        assert_eq!(seconds(410), "0.4 s");
        assert_eq!(took(431), "431 ms");
        assert_eq!(took(1300), "1.3 s");
        assert_eq!(count(1, "image", "images"), "1 image");
        assert_eq!(clock(252_999), "4:12");
        assert_eq!(clock(1_800_000), "30:00");
        assert_eq!(
            traffic(Some(5440), Some(9286)).as_deref(),
            Some("5.3 KB in · 9.1 KB out")
        );
        assert_eq!(
            traffic(None, Some(1)),
            None,
            "a container with no network of its own"
        );
    }

    #[test]
    fn an_age_is_said_in_one_unit_and_a_home_as_a_tilde() {
        assert_eq!(ago(23 * 86_400_000), "23 days ago");
        assert_eq!(ago(86_400_000), "1 day ago");
        assert_eq!(ago(5000), "just now");
        assert_eq!(
            tilde("/Users/you/.doze/containers/data", Some("/Users/you")),
            "~/.doze/containers/data"
        );
        assert_eq!(
            tilde("/Users/yourself/x", Some("/Users/you")),
            "/Users/yourself/x"
        );
        assert_eq!(tilde("/var/run/docker.sock", None), "/var/run/docker.sock");
    }
}
