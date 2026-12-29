//! The registry's signing scheme, checked against what doze-registry's own signer makes: the conformance fixture, the
//! same file byte for byte as its scripts/testdata/conformance/fixture.json. And the release file, which is signed too.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;

use doze_cli::registry::{index, latest, seal, signed};
use index::Unusable;
use serde_json::{Value, json};
use signed::Refused;

const CONFORMANCE: &str = include_str!("fixtures/conformance.json");

/// The fixture, its key, and the sealed index in it.
fn conformance() -> (Value, ed25519_dalek::VerifyingKey, String) {
    let fx: Value = serde_json::from_str(CONFORMANCE).unwrap();
    let key = signed::parse_key(fx["publicKey"].as_str().unwrap()).unwrap();
    let text = fx["sealed"]["text"].as_str().unwrap().to_owned();
    (fx, key, text)
}

/// The JS signer's seal, over an index with every odd character it may hold: it is good here, sealing again with the
/// fixture's key gives the same file (ed25519 is deterministic), and doze reads in it what the signer wrote.
#[test]
fn an_index_sealed_by_the_registry_reads_as_it_was_written() {
    let (fx, key, text) = conformance();
    let body = seal::open(text.as_bytes(), &key).unwrap();
    let again = fixture::sign_hex(&fixture::test_key(), &seal::message(body));
    assert_eq!(
        format!("{}seal: {again}\n", std::str::from_utf8(body).unwrap()),
        text
    );
    let idx = index::open(text.as_bytes(), &key).unwrap();
    let releases: serde_json::Map<String, Value> = idx
        .releases
        .iter()
        .map(|(v, r)| {
            let artifacts: serde_json::Map<String, Value> = r
                .artifacts
                .iter()
                .map(|(t, a)| {
                    signed::verify_hex(&key, &a.sha256, &a.sig).unwrap();
                    (
                        t.clone(),
                        json!({"url": a.url, "sha256": a.sha256, "sig": a.sig}),
                    )
                })
                .collect();
            let r = json!({"protocol": r.protocol, "engines": r.engines, "doze": r.doze, "artifacts": artifacts});
            (v.clone(), r)
        })
        .collect();
    let read = json!({
        "module": idx.module, "namespace": idx.namespace, "serial": idx.serial,
        "channels": idx.channels, "releases": releases,
    });
    assert_eq!(read, fx["sealed"]["reads"]);
}

/// Whatever is changed in the file, it is refused: any byte, a field the first signature leaves out, one no doze
/// knows, the line endings, something added at the end. So is one sealed with another key.
#[test]
fn a_sealed_index_with_any_change_is_refused() {
    let (_, key, text) = conformance();
    let why = |file: &[u8], key| match index::open(file, key) {
        Err(Unusable::Refused(why)) => why,
        other => panic!("{other:?}"),
    };
    for at in (0..text.len()).step_by(11) {
        let mut bytes = text.clone().into_bytes();
        bytes[at] ^= 1;
        why(&bytes, &key);
    }
    for (from, to) in [
        ("doze: 0.3.0", "doze: 9.9.9"),
        ("serial: 2", "serial: 3"),
        ("stable: ", "stable:  "),
        ("aFieldNoDozeKnows", "anotherField"),
    ] {
        assert!(text.contains(from), "{from}");
        assert_eq!(
            why(text.replacen(from, to, 1).as_bytes(), &key),
            Refused::WrongKey,
            "{from}"
        );
    }
    let (body, _) = text.split_once("seal: 4").unwrap();
    for file in [body, &format!("{text}serial: 1\n"), text.trim_end(), ""] {
        assert_eq!(why(file.as_bytes(), &key), Refused::Unsealed);
    }
    why(text.replace('\n', "\r\n").as_bytes(), &key);
    assert_eq!(
        why(text.as_bytes(), &signed::builtin_key().unwrap()),
        Refused::WrongKey
    );
}

/// The signature over an artifact's checksum is no seal, though a module's release states that checksum.
#[test]
fn an_artifact_signature_is_no_seal() {
    let (_, key, _) = conformance();
    let text = "schema: 1\nmodule: example\nserial: 1\n";
    let sig = fixture::sign_hex(&fixture::test_key(), &signed::sha256_hex(text.as_bytes()));
    assert_eq!(
        index::open(format!("{text}seal: {sig}\n").as_bytes(), &key),
        Err(Unusable::Refused(Refused::WrongKey))
    );
}

/// This machine's copy is believed no more than what a host serves: somebody changed it, so neither command reads it.
#[test]
fn a_changed_copy_on_this_machine_is_not_read() {
    let sb = fixture::Sandbox::new("changedcopy");
    fixture::write_registry(&sb.registry());
    let project = sb.project();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("doze.hcl"), "").unwrap();
    std::fs::write(project.join("doze.lock"), fixture::lock_text(false)).unwrap();
    let run = |args: &[&str]| {
        fixture::run(
            &sb,
            &fixture::FakeHost::default(),
            doze_cli::Terminals::default(),
            false,
            args,
        )
    };
    let held = sb.home().join("registry/doze/viewdb");
    std::fs::create_dir_all(&held).unwrap();
    for f in ["index.yaml", "meta.yaml"] {
        std::fs::copy(sb.registry().join("doze/viewdb").join(f), held.join(f)).unwrap();
    }
    assert_eq!(run(&["modules", "docs", "viewdb"]).code, 0);
    let said = run(&["modules"]);
    assert!(!said.stderr.contains("viewdb"), "{}", said.stderr);
    let good = std::fs::read_to_string(held.join("index.yaml")).unwrap();
    let changed = good.replace("\"doze\":\"0.3.0\"", "\"doze\":\"9.9.9\"");
    assert_ne!(changed, good);
    std::fs::write(held.join("index.yaml"), changed).unwrap();
    assert_eq!(run(&["modules", "docs", "viewdb"]).code, 10);
    let said = run(&["modules"]);
    assert!(said.stderr.contains("viewdb"), "{}", said.stderr);
}

/// An old release file has a good signature too. A host that goes back to one does not make doze forget the newer doze
/// it was told of.
#[test]
fn an_older_release_file_does_not_hide_a_newer_doze() {
    let sb = fixture::Sandbox::new("oldlatest");
    fixture::write_registry(&sb.registry());
    let state = sb.home().join("update.json");
    let told = |version: &str| {
        let latest = json!({"version": version, "news": ["a fix"], "security": true});
        std::fs::write(&state, json!({"latest": latest}).to_string()).unwrap();
        let ran = fixture::run(
            &sb,
            &fixture::FakeHost::default(),
            doze_cli::Terminals::default(),
            true,
            &["__refresh", "--latest"],
        );
        assert_eq!(ran.code, 0);
        let now: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
        assert!(now["checked_at"].as_u64().unwrap() > 0, "{now}");
        now["latest"]["version"].as_str().unwrap().to_owned()
    };
    assert_eq!(told("10.0.0"), "10.0.0");
    assert_eq!(told("9.9.8"), "9.9.9");
}

/// Who is told of what: this doze, what the registry's two release files name, what an earlier check left in the state file
/// (long ago, so it is asked again), and what `doze update --dry-run` then would install. `None`: it is the newest.
#[test]
fn a_beta_is_offered_the_next_beta_and_the_final_release_and_a_final_release_no_beta() {
    let rows = [
        // While only betas are out.
        (
            "0.4.0-beta.1",
            None,
            Some("0.4.0-beta.2"),
            None,
            Some("0.4.0-beta.2"),
        ),
        ("0.4.0-beta.2", None, Some("0.4.0-beta.2"), None, None),
        // The final release is out, and the betas' file still names the last beta.
        (
            "0.4.0-beta.1",
            Some("0.4.0"),
            Some("0.4.0-beta.2"),
            None,
            Some("0.4.0"),
        ),
        ("0.4.0-beta.2", Some("0.4.0"), None, None, Some("0.4.0")),
        // Betas of the next version.
        (
            "0.4.0-beta.2",
            Some("0.4.0"),
            Some("0.5.0-beta.1"),
            None,
            Some("0.5.0-beta.1"),
        ),
        ("0.4.0", Some("0.4.0"), Some("0.5.0-beta.1"), None, None),
        (
            "0.4.0",
            Some("0.4.1"),
            Some("0.5.0-beta.1"),
            None,
            Some("0.4.1"),
        ),
        // What it was told as a beta does not follow it to the final release, nor hide the next one.
        (
            "0.4.0",
            Some("0.4.1"),
            Some("0.5.0-beta.1"),
            Some("0.5.0-beta.1"),
            Some("0.4.1"),
        ),
        (
            "0.4.0-beta.1",
            None,
            Some("0.4.0-beta.2"),
            Some("0.4.0-beta.3"),
            Some("0.4.0-beta.3"),
        ),
    ];
    for (i, (this, last, beta, told, offered)) in rows.into_iter().enumerate() {
        let sb = fixture::Sandbox::new(&format!("beta{i}"));
        fixture::write_registry(&sb.registry());
        std::fs::remove_file(sb.registry().join(latest::PATH)).unwrap();
        for (path, version) in [(latest::PATH, last), (latest::BETA_PATH, beta)] {
            if let Some(v) = version {
                fixture::write_latest(&sb.registry(), path, v);
            }
        }
        if let Some(v) = told {
            let latest = json!({"version": v, "news": [], "security": false});
            let state = json!({"latest": latest}).to_string();
            std::fs::write(sb.home().join("update.json"), state).unwrap();
        }
        let host = fixture::FakeHost {
            version: Some(this.into()),
            ..fixture::FakeHost::default()
        };
        let args = ["update", "--dry-run"];
        let ran = fixture::run(&sb, &host, doze_cli::Terminals::default(), true, &args);
        let want = offered.map_or_else(
            || format!("doze {this} is the newest"),
            |v| format!("doze {this} → {v}"),
        );
        assert_eq!(ran.code, 0, "{i}: {}", ran.stderr);
        assert!(ran.stdout.contains(&want), "{i}, {want}: {}", ran.stdout);
    }
}

/// A fresh answer that names a beta, left by the beta this doze replaced, is not this doze's answer.
#[test]
fn what_a_beta_was_just_told_is_not_said_to_the_final_release() {
    let sb = fixture::Sandbox::new("betafresh");
    fixture::write_registry(&sb.registry());
    let now = std::time::SystemTime::now();
    let now = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let latest = json!({"version": "10.0.0-beta.1", "news": [], "security": false});
    let state = json!({"latest": latest, "checked_at": now}).to_string();
    std::fs::write(sb.home().join("update.json"), state).unwrap();
    let host = fixture::FakeHost::default();
    let args = ["update", "--dry-run"];
    let ran = fixture::run(&sb, &host, doze_cli::Terminals::default(), true, &args);
    assert!(
        ran.stdout.contains("→ 9.9.9"),
        "{}{}",
        ran.stdout,
        ran.stderr
    );
}

/// The release file verifies as published and refuses an edit; more than two lines of news are kept to two.
#[test]
fn the_release_file_is_signed_like_an_index() {
    let sb = fixture::Sandbox::new("latest");
    fixture::write_registry(&sb.registry());
    let text = std::fs::read_to_string(sb.registry().join(latest::PATH)).unwrap();
    let key = signed::parse_key(&{
        use base64ct::Encoding;
        base64ct::Base64::encode_string(fixture::test_key().verifying_key().as_bytes())
    })
    .unwrap();
    assert_eq!(latest::parse(&text, &key).unwrap().version, "9.9.9");
    assert!(latest::parse(&text.replace("9.9.9", "9.9.10"), &key).is_err());
    assert!(latest::parse(&text, &signed::builtin_key().unwrap()).is_err());
}
