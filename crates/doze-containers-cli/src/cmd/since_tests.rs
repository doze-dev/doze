#![allow(clippy::unwrap_used)]
use super::*;
use crate::cmd::scripted::{Scripted, container, known};
use serde_json::json;

/// 2026-12-29T09:00:00Z.
const NOW: u64 = 1_798_534_800_000;

#[test]
fn every_form_docker_takes_names_its_moment() {
    let at = |s: &str| moment(s, NOW, 7200).map(|ns| ns - 1_798_534_800 * SECOND);
    let minutes = |n: i64| Some(n * 60 * SECOND);
    for (said, want) in [
        ("10m", minutes(-10)),
        ("1h30m", minutes(-90)),
        ("1.5h", minutes(-90)),
        ("0.5m300ms", Some(-30_300_000_000)),
        ("2026-12-29T09:00:00Z", Some(0)),
        ("2026-12-29T09:00:00.000000005Z", Some(5)),
        ("2026-12-29T10:30:00+01:30", Some(0)),
        ("2026-12-29T03:30-05:30", Some(0)),
        // This machine is two hours east.
        ("2026-12-29T11:00:00", Some(0)),
        ("2026-12-29 11:01", minutes(1)),
        ("2026-12-29", minutes(-11 * 60)),
        ("1798534800", Some(0)),
        (
            "2024-02-29T00:00Z",
            Some(1_709_164_800 * SECOND - 1_798_534_800 * SECOND),
        ),
        ("1798534800.25", Some(SECOND / 4)),
    ] {
        assert_eq!(at(said), want, "{said}");
    }
    for wrong in [
        "",
        "yesterday",
        "10",
        "10x",
        "2026-13-01",
        "2026-02-29",
        "2026-04-31",
        "2026-12-29T25:00",
        "1.2.3",
        "m",
        "-5m",
        "é",
    ] {
        let said = moment(wrong, NOW, 0);
        // A bare number is seconds since 1970, as with docker.
        assert_eq!(said.is_some(), wrong == "10", "{wrong}: {said:?}");
    }
}

#[test]
fn the_moment_and_the_stamp_agree() {
    for ms in [0, 951_782_400_000, NOW, 4_102_444_800_000] {
        assert_eq!(
            time(&rfc3339(ms), 0),
            Some(i64::try_from(ms).unwrap() * 1_000_000)
        );
    }
}

fn web_logs(tag: &str, args: &[&str]) -> (u8, String, String, serde_json::Value) {
    let mut script = known(&container("web", "running", json!({}))).to_vec();
    script.push(json!({"on": "container.logs", "frames": [{"ok": {"stream": "T1"}}]}).to_string());
    script.push(
        json!({"on": "stream", "when": {"stream": "T1"}, "frames": [
            [1, "2026-12-29T08:00:00.1Z old\n"],
            [2, "2026-12-29T08:59:59Z old too\n"],
            [2, "2026-12-29T09:00:01Z bad\n"],
            [1, "2026-12-29T09:00:00Z new\n"],
            [1, "2026-12-29T09:00:02Z  last"],
        ]})
        .to_string(),
    );
    let s = Scripted::new(tag, &script);
    let (code, out, err) = s.dzc(args);
    let asked = s.asked("container.logs").pop().unwrap_or_default();
    (code, out, err, asked)
}

#[test]
fn logs_since_prints_only_what_came_after_without_the_times_it_asked_for() {
    let when = "2026-12-29T09:00:00Z";
    let (code, out, err, asked) = web_logs("since", &["logs", "--since", when, "web"]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "new\n last", "bad\n")
    );
    assert_eq!(asked["timestamps"], true);
    let (_, out, _, _) = web_logs("since-t", &["logs", "-t", "--since", when, "web"]);
    assert!(out.starts_with("2026-12-29T09:00:00Z new\n"), "{out}");
}

/// A line longer than a piece of the log: each piece has a time, and none of them is the line's.
#[test]
fn a_long_line_comes_out_whole() {
    let line = "a".repeat(40_000) + "\n";
    let pieces: Vec<String> = line
        .as_bytes()
        .chunks(PIECE)
        .map(|p| format!("2026-12-29T09:00:00.5Z {}", std::str::from_utf8(p).unwrap()))
        .collect();
    let since = |stamped| Since::new((NOW as i64) * 1_000_000, stamped);
    let framed = since(false);
    let got: Vec<u8> = pieces
        .iter()
        .flat_map(|p| framed.judged(p.as_bytes()).to_vec())
        .collect();
    assert_eq!(String::from_utf8(got).unwrap(), line);
    // Without frames the pieces run into each other, and come cut anywhere.
    let all = "2026-12-29T08:59:59Z old\n".to_owned()
        + &pieces.concat()
        + "2026-12-29T09:00:01Z b c\n2026-12-29T09:00:01Z $ ";
    for cut in [1, 7, 4096, PIECE, 100_000] {
        let mut raw = since(false);
        let mut got = Vec::new();
        for chunk in all.as_bytes().chunks(cut) {
            got.extend(raw.feed(chunk));
        }
        got.extend(raw.rest());
        assert_eq!(
            String::from_utf8(got).unwrap(),
            format!("{line}b c\n$ "),
            "{cut}"
        );
    }
    assert_eq!(
        since(true).judged(b"2026-12-29T09:00:01Z b"),
        b"2026-12-29T09:00:01Z b"
    );
}

#[test]
fn a_since_that_is_no_time_is_refused_with_its_forms() {
    let (code, _, err, asked) = web_logs("when", &["logs", "--since", "yesterday", "web"]);
    assert_eq!(code, 2, "{err}");
    assert!(
        err.contains("`yesterday` is not a time") && err.contains("10m"),
        "{err}"
    );
    assert!(asked.is_null());
}

#[test]
fn a_tail_of_all_is_the_whole_log() {
    for (tail, asked_for) in [("all", json!(null)), ("-1", json!(null)), ("5", json!(5))] {
        let (code, _, err, asked) = web_logs("tail", &["logs", "--tail", tail, "web"]);
        assert_eq!((code, &asked["tail"]), (0, &asked_for), "{err}");
    }
    let (code, _, err, _) = web_logs("tail", &["logs", "-n", "few", "web"]);
    assert!(code == 2 && err.contains("all"), "{err}");
}
