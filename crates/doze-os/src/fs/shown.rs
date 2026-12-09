//! Paths as a person reads them. On Windows a canonical path is verbatim (`\\?\C:\…`, `\\?\UNC\server\share\…`): the
//! prefix tells the system to skip its own parsing and means nothing to a person, so nothing doze shows carries it.
//! One home for every surface that shows a path (doctor, the app's Settings › Machine, the CLI's run reports).

use std::path::Path;

/// `p` as a person reads it: without a verbatim prefix (`\\?\UNC\` becomes `\\`); any other path as it is.
pub fn shown(p: &Path) -> String {
    shown_text(&p.display().to_string())
}

/// `text` with every verbatim prefix taken out of the paths in it, wherever they are in the text (a line that quotes a
/// path, a script, an error from the system).
pub fn shown_text(text: &str) -> String {
    if !text.contains(r"\\?\") {
        return text.to_owned();
    }
    text.replace(r"\\?\UNC\", r"\\").replace(r"\\?\", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_prefix_is_never_shown() {
        assert_eq!(shown_text(r"\\?\C:\Users\me\x"), r"C:\Users\me\x");
        assert_eq!(shown_text(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert_eq!(
            shown_text(r"see \\?\C:\a\log and \\?\D:\b"),
            r"see C:\a\log and D:\b"
        );
        assert_eq!(shown_text("/Users/me/.doze"), "/Users/me/.doze");
        assert_eq!(shown(Path::new("/tmp/x")), "/tmp/x");
    }
}
