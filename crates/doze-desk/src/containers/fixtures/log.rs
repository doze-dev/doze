//! The kept logs of the boards' containers.

use super::{long_log, why};

/// The last lines a container of the boards wrote (its kept log), for its page's "What it said" and Logs tab, as the
/// engine sends them: each with its time in UTC in front (board app-07 reads them at +05:30: 14:15:02).
#[must_use]
pub fn log(name: &str) -> Vec<String> {
    let lines: &[&str] = match name {
        "blog-api-1" => return long_log::lines(),
        "blog-db-1" => &[
            "2026-10-11T08:45:02.118000000Z database system is ready to accept connections",
            "2026-10-11T09:40:44.502000000Z checkpoint complete",
            "2026-10-11T09:45:44.007000000Z received fast shutdown request",
        ],
        "happy_kare" => &[
            "2026-10-11T14:03:10.000000000Z /docker-entrypoint.sh: Configuration complete; ready for start up",
            "2026-10-11T14:03:12.000000000Z 172.17.0.1 - - [11/Oct/2026:14:03:12 +0000] \"GET / HTTP/1.1\" 200 615",
        ],
        other => match why::log(other) {
            Some(lines) => return lines,
            None => &["2026-10-11T14:03:12.000000000Z listening on :3000"],
        },
    };
    lines.iter().map(|l| (*l).to_owned()).collect()
}
