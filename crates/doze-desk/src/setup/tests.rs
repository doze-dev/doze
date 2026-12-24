use super::{Header, Ink, config_files, paint, read, stamp};

/// The inks of a one-line snippet's stretches, each with its text.
fn inks(src: &str) -> Vec<(String, Ink)> {
    let (lines, _) = paint(src);
    lines
        .iter()
        .flat_map(|l| {
            l.spans
                .iter()
                .map(|(r, ink)| (l.text[r.clone()].to_owned(), *ink))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn has(src: &str, want: &[(&str, Ink)]) {
    let got = inks(src);
    for (text, ink) in want {
        if *ink == Ink::Plain {
            // Plain is what no stretch covers.
            assert!(
                !got.iter().any(|(t, _)| t == text),
                "{src:?}: {text:?} is coloured in {got:?}"
            );
            continue;
        }
        assert!(
            got.iter().any(|(t, i)| t == text && i == ink),
            "{src:?}: no {text:?} as {ink:?} in {got:?}"
        );
    }
}

/// HCL snippets and the inks their stretches take (Plain: no colour at all).
#[rustfmt::skip]
const TABLE: &[(&str, &[(&str, Ink)])] = {
    use Ink::*;
    &[
        (
            "stack = \"shop\"",
            &[("stack", Key), ("=", Punct), ("\"", Str), ("shop", Str)],
        ),
        (
            "service \"db\" {\n}",
            &[
                ("service", Block),
                ("\"", Label),
                ("db", Label),
                ("{", Punct),
            ],
        ),
        (
            "module postgres \"db\" { version = 16 }",
            &[
                ("module", Block),
                ("postgres", Label),
                ("db", Label),
                ("version", Key),
                ("16", Num),
            ],
        ),
        (
            "defaults {\n  names = true\n}",
            &[("defaults", Block), ("names", Key), ("true", Lit)],
        ),
        ("a = null", &[("a", Key), ("null", Lit)]),
        ("a = 1.5e3", &[("1.5e3", Num)]),
        ("# a note\n", &[("# a note", Comment)]),
        ("// a note\n", &[("// a note", Comment)]),
        (
            "/* one\ntwo */ a = 1",
            &[("/* one", Comment), ("two */", Comment), ("a", Key)],
        ),
        (
            "env = { URL = module.db.url }",
            &[("env", Key), ("URL", Key), ("module", Plain)],
        ),
        ("o = { a: 1 }", &[("a", Key)]),
        (
            "u = \"http://${app.api.address}/x\"",
            &[
                ("${", Interp),
                ("app", Interp),
                ("address", Interp),
                ("}", Interp),
                ("http://", Str),
                ("/x", Str),
            ],
        ),
        (
            "u = \"${a ? \"${b}\" : 2}\"",
            &[("${", Interp), ("b", Interp), ("2", Num)],
        ),
        (
            "c = <<EOF\nhello ${name}\nEOF\n",
            &[
                ("<<EOF", Heredoc),
                ("hello ", Str),
                ("name", Interp),
                ("EOF", Heredoc),
            ],
        ),
        (
            "c = <<-EOT\n  x\n  EOT\n",
            &[("<<-EOT", Heredoc), ("  x", Str), ("  EOT", Heredoc)],
        ),
        (
            "l = [for s in xs : upper(s)]",
            &[("l", Key), ("for", Plain), ("upper", Plain)],
        ),
    ]
};

#[test]
fn each_kind_of_token_takes_its_ink() {
    for (src, want) in TABLE {
        has(src, want);
    }
}

#[test]
fn a_for_in_an_object_is_no_block() {
    let (_, heads) = paint("m = { for k, v in x : k => v }\n");
    assert!(heads.is_empty());
    has(
        "m = { for k, v in x : k => v }",
        &[("m", Ink::Key), ("for", Ink::Plain)],
    );
}

#[test]
fn instance_blocks_are_headers_with_their_names() {
    let src = "stack = \"s\"\n\nmodule postgres \"db\" {\n  version = 16\n}\n\napp \"api\" {\n  env = { A = \"b\" }\n  \
               volume \"data\" { path = \"/d\" }\n}\ndefaults {\n}\ncontainer \"search\" {}\nuse \"cache\" {}\n";
    let (lines, heads) = paint(src);
    let got: Vec<(usize, &str, &str, &str)> = heads
        .iter()
        .map(|h: &Header| {
            (
                h.line,
                h.kind.as_str(),
                h.name.as_str(),
                &lines[h.line].text[h.at.clone()],
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (2, "module", "db", "\"db\""),
            (6, "app", "api", "\"api\""),
            (12, "container", "search", "\"search\""),
            (13, "use", "cache", "\"cache\""),
        ]
    );
}

#[test]
fn tabs_become_spaces_and_the_inks_follow() {
    let (lines, _) = paint("a {\n\tb\t= 1\r\n}");
    assert_eq!(lines[1].text, "    b   = 1");
    let one: Vec<_> = lines[1]
        .spans
        .iter()
        .map(|(r, i)| (&lines[1].text[r.clone()], *i))
        .collect();
    assert_eq!(
        one,
        vec![("b", Ink::Key), ("=", Ink::Punct), ("1", Ink::Num)]
    );
    assert_eq!(lines.len(), 3);
}

#[test]
fn a_broken_file_still_paints_and_never_fails() {
    // An unclosed heredoc: the scanner gives up on the rest; the rough painter colours it.
    let (lines, _) = paint("a = 1\nb = <<EOF\nnever closed\nc = \"x\" # note\n");
    assert_eq!(lines.len(), 4);
    let all: Vec<_> = lines
        .iter()
        .flat_map(|l| {
            l.spans
                .iter()
                .map(|(r, i)| (l.text[r.clone()].to_owned(), *i))
        })
        .collect();
    assert!(all.contains(&("a".into(), Ink::Key)), "{all:?}");
    assert!(all.contains(&("# note".into(), Ink::Comment)), "{all:?}");
    assert!(all.contains(&("\"x\"".into(), Ink::Str)), "{all:?}");
    // An unclosed block comment runs to the end; an unclosed string and stray bytes are taken.
    has(
        "a = 1\n/* never\nb = 2",
        &[("/* never", Ink::Comment), ("b = 2", Ink::Comment)],
    );
    for src in [
        "service \"db {\n",
        "a = \"x\nb = 1",
        "}}}{{{",
        "a = ${",
        "\u{feff}x = 1",
        "é = \"ü\"\t# ✓",
    ] {
        let (lines, _) = paint(src);
        for l in &lines {
            for (r, _) in &l.spans {
                assert!(
                    l.text.get(r.clone()).is_some(),
                    "{src:?}: {r:?} in {:?}",
                    l.text
                );
            }
        }
    }
    assert_eq!(paint("\u{feff}x = 1").0[0].text, "x = 1");
}

#[test]
fn a_config_that_calls_env_reads_dotenv() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("doze.hcl"), d.path().join("a.auto.doze.vars"));
    let reads = |text: &str| {
        std::fs::write(&b, text).unwrap();
        super::reads_dotenv(&[a.clone(), b.clone()])
    };
    std::fs::write(&a, "app \"a\" {\n  env = env_of(module.db)\n}\n").unwrap();
    assert!(!reads(""));
    assert!(!reads("x = my_env(1)\n"));
    assert!(reads("x = upper(env(\"KEY\"))\n"));
    assert!(reads("env(\"KEY\")"));
}

#[test]
fn the_files_are_the_loads_files_in_its_order() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("doze.hcl"), "stack = \"x\"\n").unwrap();
    std::fs::write(d.path().join("b.doze.hcl"), "app \"b\" {}\n").unwrap();
    std::fs::write(d.path().join("a.doze.hcl"), "app \"a\" {}\n").unwrap();
    std::fs::write(d.path().join("other.hcl"), "x = 1\n").unwrap();
    let names: Vec<String> = config_files(d.path())
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["doze.hcl", "a.doze.hcl", "b.doze.hcl"]);
    let s = read(d.path());
    assert_eq!(s.files.len(), 3);
    assert_eq!(s.files[1].headers[0].name, "a");
    assert_eq!(s.stamp, stamp(d.path()));
    // A folder with no doze.hcl: every *.hcl.
    std::fs::remove_file(d.path().join("doze.hcl")).unwrap();
    assert_eq!(config_files(d.path()).len(), 3);
    // A file added changes the stamp.
    let before = stamp(d.path());
    std::fs::write(d.path().join("c.hcl"), "").unwrap();
    assert_ne!(before, stamp(d.path()));
}

#[test]
fn market_paints_every_block_it_declares() {
    let src = include_str!("../../testdata/go/hcl/market.hcl");
    let (lines, heads) = paint(src);
    assert_eq!(lines.len(), src.lines().count());
    let names: Vec<&str> = heads.iter().map(|h| h.name.as_str()).collect();
    for n in ["postgres", "orders", "catalog"] {
        assert!(names.contains(&n), "{n} not among {names:?}");
    }
    // 2,000 lines paint at once.
    let big = src.repeat(7);
    let t = std::time::Instant::now();
    let (lines, _) = paint(&big);
    assert!(lines.len() > 2000);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        t.elapsed()
    );
}
