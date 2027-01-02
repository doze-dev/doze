//! What [`super::level`] must answer, worked out the slow and plain way: every pattern looked for at every place, in
//! order. It is what read the levels until 2027-01, when one line cost 13 to 20 µs; the tests and the fuzz target
//! `fuzz_level` compare the two. It stands alone, so that it shares no mistake with the code it checks.

/// The words a level is written as, in the order they are looked for, with the level each means.
const WORDS: [(&str, &str); 16] = [
    ("fatal", "error"),
    ("panic", "error"),
    ("critical", "error"),
    ("error", "error"),
    ("err", "error"),
    ("warning", "warn"),
    ("warn", "warn"),
    ("wrn", "warn"),
    ("info", "info"),
    ("inf", "info"),
    ("notice", "info"),
    ("log", "info"),
    ("debug", "debug"),
    ("dbg", "debug"),
    ("trace", "debug"),
    ("trc", "debug"),
];

/// The word of the level `line` says.
pub(crate) fn level(line: &str) -> Option<&'static str> {
    let lowered: String = line.chars().take(120).map(lower).collect();
    let bytes = lowered.as_bytes();
    let head = bytes.get(..120).unwrap_or(bytes);
    keyed(head).or_else(|| near_front(head.get(..60).unwrap_or(head)))
}

/// Lowered to one character, as Go does: only `İ` lowers to two.
fn lower(c: char) -> char {
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(l), None) => l,
        _ => 'i',
    }
}

fn keyed(head: &[u8]) -> Option<&'static str> {
    for key in ["level", "lvl", "severity", "loglevel"] {
        for pattern in [
            format!("\"{key}\":"),
            format!("\"{key}\": "),
            format!("{key}="),
        ] {
            let Some(at) = find(head, &pattern) else {
                continue;
            };
            let rest = head.get(at + pattern.len()..).unwrap_or_default();
            let value: Vec<u8> = rest
                .iter()
                .copied()
                .skip_while(|b| b"\" ".contains(b))
                .take_while(|b| !b"\", }".contains(b))
                .collect();
            if let Some(level) = value_level(&value) {
                return Some(level);
            }
        }
    }
    None
}

fn near_front(head: &[u8]) -> Option<&'static str> {
    WORDS.iter().find_map(|&(w, level)| {
        let around = [
            format!("[{w}]"),
            format!(" {w} "),
            format!("|{w}|"),
            format!(" {w}:"),
        ];
        let leading = [format!("{w} "), format!("{w}:")];
        let found = around.iter().any(|p| find(head, p).is_some())
            || leading.iter().any(|p| head.starts_with(p.as_bytes()));
        found.then_some(level)
    })
}

fn value_level(v: &[u8]) -> Option<&'static str> {
    match v {
        b"10" | b"20" => Some("debug"),
        b"30" => Some("info"),
        b"40" => Some("warn"),
        b"50" | b"60" => Some("error"),
        _ => WORDS
            .iter()
            .find(|(w, _)| w.as_bytes() == v)
            .map(|&(_, level)| level),
    }
}

fn find(hay: &[u8], needle: &str) -> Option<usize> {
    hay.windows(needle.len())
        .position(|w| w == needle.as_bytes())
}
