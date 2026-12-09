//! The transcripts' sandbox, in every form doze can print it, as one word.

/// Every form of the sandbox a person could see, as `{sandbox}`: as given, as the system resolves it (`canon`: on
/// Windows a verbatim `\\?\C:\…` path, with 8.3 short names spelled out), that resolved path as doze shows it (no
/// verbatim prefix, `doze_os::fs::shown`), and each of those with its backslashes doubled, as JSON writes them.
/// Longest first, so a form that holds another is replaced whole.
pub(crate) fn sandboxed(text: &str, root: &str, canon: &str) -> String {
    let mut forms: Vec<String> = Vec::new();
    for f in [
        canon.to_owned(),
        doze_os::fs::shown_text(canon),
        root.to_owned(),
    ] {
        for g in [f.replace('\\', "\\\\"), f] {
            if !g.is_empty() && !forms.contains(&g) {
                forms.push(g);
            }
        }
    }
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms
        .iter()
        .fold(text.to_owned(), |t, f| t.replace(f.as_str(), "{sandbox}"))
}

/// The sandbox in every form doze can print it is `{sandbox}`, on every system: a Windows sandbox whose resolved path
/// is verbatim and long-named (`\\?\C:\Users\runneradmin\…`) while the given one is short-named (`RUNNER~1`).
#[test]
fn every_form_of_the_sandbox_is_one_word() {
    let root = r"C:\Users\RUNNER~1\AppData\Local\Temp\dz-t-1-0";
    let canon = r"\\?\C:\Users\runneradmin\AppData\Local\Temp\dz-t-1-0";
    let shown = r"C:\Users\runneradmin\AppData\Local\Temp\dz-t-1-0";
    for (text, want) in [
        (
            format!("  ✓  home  {shown}\\home"),
            r"  ✓  home  {sandbox}\home".to_owned(),
        ),
        (format!("{canon}\\home"), r"{sandbox}\home".to_owned()),
        (format!("{root}\\home"), r"{sandbox}\home".to_owned()),
        (
            format!("\"detail\": \"{}\\\\home\"", shown.replace('\\', "\\\\")),
            r#""detail": "{sandbox}\\home""#.to_owned(),
        ),
    ] {
        assert_eq!(sandboxed(&text, root, canon), want, "{text}");
    }
    assert_eq!(
        sandboxed("/private/tmp/x/home", "/tmp/x", "/private/tmp/x"),
        "{sandbox}/home"
    );
}
