//! The whole command on one screen (board 17). The list is about the engine; containers themselves are docker's.
//! A word is listed here once it exists.

use crate::invocation::Invocation;

const WORDS: [(&str, &str); 8] = [
    ("status [-w]", "engine, last wake, disk, docker"),
    (
        "wake · sleep · stop",
        "the engine (sleep and stop ask while containers run)",
    ),
    (
        "doctor [--quick]",
        "checks, with the fix for each; --docker: what works with docker",
    ),
    ("logs [-f] [-n N]", "the engine's own log"),
    (
        "disk · clean [--dry-run]",
        "what the disk holds, and reclaiming it",
    ),
    (
        "env · shell-init · context · default",
        "pointing docker here",
    ),
    (
        "install [--previous]",
        "set the engine up here (newer replaces older, one back kept)",
    ),
    (
        "uninstall",
        "remove the engine; your data stays unless you say",
    ),
];

/// The root help.
#[must_use]
pub fn root(inv: &Invocation) -> String {
    let width = 27.max(inv.cmd("top").chars().count() + 3);
    let mut out = String::from(
        "A container engine that sleeps when idle. Use your own docker CLI with it.\n\n",
    );
    out.push_str(&format!(
        "  {:<width$}the list (-a includes stopped)\n",
        inv.program()
    ));
    out.push_str(&format!(
        "  {:<width$}the live view (full screen)\n",
        inv.cmd("top")
    ));
    for (word, what) in WORDS {
        if word.chars().count() + 3 > width {
            out.push_str(&format!("  {word}    {what}\n"));
        } else {
            out.push_str(&format!("  {word:<width$}{what}\n"));
        }
    }
    out.push_str("\n  -o table|plain|json   --no-color\n");
    out.push_str("  Containers themselves: docker run, docker compose, docker build.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Board cli-17.
    #[test]
    fn the_whole_command_fits_one_screen() {
        assert_eq!(
            root(&Invocation::dzc()),
            "A container engine that sleeps when idle. Use your own docker CLI with it.

  dzc                        the list (-a includes stopped)
  dzc top                    the live view (full screen)
  status [-w]                engine, last wake, disk, docker
  wake · sleep · stop        the engine (sleep and stop ask while containers run)
  doctor [--quick]           checks, with the fix for each; --docker: what works with docker
  logs [-f] [-n N]           the engine's own log
  disk · clean [--dry-run]   what the disk holds, and reclaiming it
  env · shell-init · context · default    pointing docker here
  install [--previous]       set the engine up here (newer replaces older, one back kept)
  uninstall                  remove the engine; your data stays unless you say

  -o table|plain|json   --no-color
  Containers themselves: docker run, docker compose, docker build.
"
        );
        let doze = root(&Invocation::doze());
        assert!(doze.contains("  doze containers            the list (-a includes stopped)\n"));
        assert!(doze.contains("  doze containers top        the live view (full screen)\n"));
    }
}
