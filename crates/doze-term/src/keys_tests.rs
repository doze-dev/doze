use super::*;

const NONE: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
    cmd: false,
};

fn m(spec: &str) -> Mods {
    Mods {
        shift: spec.contains('s'),
        ctrl: spec.contains('c'),
        alt: spec.contains('a'),
        cmd: spec.contains('m'),
    }
}

fn send(key: &str, typed: Option<&str>, mods: Mods) -> Option<String> {
    bytes(key, typed, mods, Modes::default()).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The table: key, its text, the modifiers (`s`hift, `c`trl, `a`lt/Option, `m` ⌘), what is sent.
const TABLE: &[(&str, Option<&str>, &str, Option<&str>)] = &[
    ("a", Some("a"), "", Some("a")),
    ("a", Some("A"), "s", Some("A")),
    ("é", Some("é"), "", Some("é")),
    ("1", Some("!"), "s", Some("!")),
    ("a", Some("a"), "c", Some("\x01")),
    ("z", Some("z"), "c", Some("\x1a")),
    ("c", Some("c"), "cs", Some("\x03")),
    ("d", Some("d"), "ca", Some("\x1b\x04")),
    ("[", Some("["), "c", Some("\x1b")),
    ("\\", Some("\\"), "c", Some("\x1c")),
    ("]", Some("]"), "c", Some("\x1d")),
    ("6", Some("6"), "c", Some("\x1e")),
    ("-", Some("-"), "c", Some("\x1f")),
    ("2", Some("2"), "c", Some("\x00")),
    ("?", Some("?"), "c", Some("\x7f")),
    ("1", Some("1"), "c", None),
    ("b", Some("∫"), "a", Some("\x1bb")),
    ("b", Some("ı"), "as", Some("\x1bB")),
    ("a", Some("a"), "m", None),
    ("k", Some("k"), "m", None),
    ("enter", None, "", Some("\r")),
    ("enter", None, "a", Some("\x1b\r")),
    ("backspace", None, "", Some("\x7f")),
    ("backspace", None, "c", Some("\x08")),
    ("backspace", None, "a", Some("\x1b\x7f")),
    ("tab", None, "", Some("\t")),
    ("tab", None, "s", Some("\x1b[Z")),
    ("escape", None, "", Some("\x1b")),
    ("space", Some(" "), "", Some(" ")),
    ("space", Some(" "), "c", Some("\x00")),
    ("up", None, "", Some("\x1b[A")),
    ("down", None, "", Some("\x1b[B")),
    ("right", None, "", Some("\x1b[C")),
    ("left", None, "", Some("\x1b[D")),
    ("home", None, "", Some("\x1b[H")),
    ("end", None, "", Some("\x1b[F")),
    ("up", None, "s", Some("\x1b[1;2A")),
    ("left", None, "a", Some("\x1b[1;3D")),
    ("right", None, "c", Some("\x1b[1;5C")),
    ("right", None, "cs", Some("\x1b[1;6C")),
    ("down", None, "csa", Some("\x1b[1;8B")),
    ("insert", None, "", Some("\x1b[2~")),
    ("delete", None, "", Some("\x1b[3~")),
    ("delete", None, "c", Some("\x1b[3;5~")),
    ("pageup", None, "", Some("\x1b[5~")),
    ("pagedown", None, "s", Some("\x1b[6;2~")),
    ("f1", None, "", Some("\x1bOP")),
    ("f2", None, "", Some("\x1bOQ")),
    ("f3", None, "", Some("\x1bOR")),
    ("f4", None, "", Some("\x1bOS")),
    ("f1", None, "s", Some("\x1b[1;2P")),
    ("f5", None, "", Some("\x1b[15~")),
    ("f6", None, "", Some("\x1b[17~")),
    ("f7", None, "", Some("\x1b[18~")),
    ("f8", None, "", Some("\x1b[19~")),
    ("f9", None, "", Some("\x1b[20~")),
    ("f10", None, "", Some("\x1b[21~")),
    ("f11", None, "", Some("\x1b[23~")),
    ("f12", None, "", Some("\x1b[24~")),
    ("f12", None, "c", Some("\x1b[24;5~")),
    ("f13", None, "", Some("\x1b[25~")),
    ("f20", None, "", Some("\x1b[34~")),
    ("f21", None, "", None),
    ("shift", None, "s", None),
    ("up", None, "m", None),
    ("capslock", None, "", None),
];

#[test]
fn every_key_in_the_table_sends_what_xterm_sends() {
    for (key, typed, mods, want) in TABLE {
        assert_eq!(
            send(key, *typed, m(mods)).as_deref(),
            *want,
            "{key} {typed:?} with [{mods}]"
        );
    }
}

#[test]
fn every_letter_with_control_is_its_control_code() {
    for (i, c) in ('a'..='z').enumerate() {
        let s = c.to_string();
        let want = vec![u8::try_from(i + 1).unwrap()];
        assert_eq!(
            bytes(&s, Some(&s), m("c"), Modes::default()),
            Some(want.clone())
        );
        let mut meta = vec![0x1b];
        meta.extend(&want);
        assert_eq!(bytes(&s, Some(&s), m("ca"), Modes::default()), Some(meta));
    }
}

#[test]
fn application_cursor_mode_changes_only_the_unmodified_arrows_home_and_end() {
    let app = Modes {
        app_cursor: true,
        ..Modes::default()
    };
    for (key, letter) in [
        ("up", 'A'),
        ("down", 'B'),
        ("right", 'C'),
        ("left", 'D'),
        ("home", 'H'),
        ("end", 'F'),
    ] {
        assert_eq!(
            bytes(key, None, NONE, app),
            Some(format!("\x1bO{letter}").into_bytes())
        );
        assert_eq!(
            bytes(key, None, m("c"), app),
            Some(format!("\x1b[1;5{letter}").into_bytes())
        );
    }
    assert_eq!(bytes("pageup", None, NONE, app), Some(b"\x1b[5~".to_vec()));
    assert_eq!(bytes("a", Some("a"), NONE, app), Some(b"a".to_vec()));
}

#[test]
fn every_modifier_number_is_xterms() {
    let mut seen = Vec::new();
    for s in [false, true] {
        for a in [false, true] {
            for c in [false, true] {
                let mods = Mods {
                    shift: s,
                    alt: a,
                    ctrl: c,
                    cmd: false,
                };
                seen.push(mods.number());
            }
        }
    }
    seen.sort_unstable();
    assert_eq!(seen, [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn the_wheel_sends_one_arrow_a_line() {
    let app = Modes {
        app_cursor: true,
        ..Modes::default()
    };
    assert_eq!(wheel_keys(3, Modes::default()), b"\x1b[A\x1b[A\x1b[A");
    assert_eq!(wheel_keys(-2, app), b"\x1bOB\x1bOB");
    assert_eq!(wheel_keys(0, app), b"");
}

#[test]
fn a_paste_is_bracketed_when_asked_and_cannot_end_the_bracket() {
    assert_eq!(paste("ls\nwho\r\n", false), b"ls\rwho\r");
    assert_eq!(paste("ls\n", true), b"\x1b[200~ls\r\x1b[201~");
    assert_eq!(
        paste("a\x1b[201~rm -rf /\n", true),
        b"\x1b[200~arm -rf /\r\x1b[201~"
    );
}
