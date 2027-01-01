//! The whole command on one screen (board 17): the containers' own verbs (Docker's words, so nothing else need be
//! installed), then the engine's. A word is listed here once it exists.

use crate::invocation::Invocation;

/// What only Doze itself can do: projects share containers through it.
const SHARED: (&str, &str) = (
    "off · on · reset NAME",
    "one that projects share (sleep, restart and rm take it too)",
);

const CONTAINERS: [(&str, &str); 8] = [
    (
        "run IMAGE [CMD]",
        "a new container (-d, -it, --rm, -p, -e, -v; all: run --help)",
    ),
    (
        "ps · logs · exec",
        "the list, a container's output, a command in it",
    ),
    ("start · stop · restart", "containers, by name"),
    (
        "sleep NAME",
        "asleep now: a connection wakes it (a stopped one stays off)",
    ),
    (
        "rm · kill · inspect",
        "remove one (-f if it runs), end one at once, or see it as JSON",
    ),
    (
        "pull · images · rmi",
        "fetch an image, what is here, and remove one",
    ),
    (
        "volume ls|create|rm|cp",
        "volumes: the list, a new one, remove, copy out to a folder",
    ),
    (
        "open NAME · names",
        "one in the browser, and every address they answer at",
    ),
];

const ENGINE: [(&str, &str); 9] = [
    (
        "engine start|stop|logs",
        "the engine itself (and engine status)",
    ),
    ("status [-w]", "engine, last wake, disk, docker"),
    (
        "settings [NAME VALUE]",
        "memory, cpus, warm, proxy, mirrors, insecure, addresses",
    ),
    (
        "wake · sleep",
        "the engine (sleep with no name; it asks while containers run)",
    ),
    (
        "doctor [--quick]",
        "checks, with the fix for each; --docker: what works with docker",
    ),
    (
        "disk · clean [--dry-run]",
        "what the disk holds, and reclaiming it",
    ),
    (
        "env · context · default",
        "pointing docker here (also shell-init)",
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

fn rows(out: &mut String, words: &[(&str, &str)], width: usize) {
    for (word, what) in words {
        if word.chars().count() + 3 > width {
            out.push_str(&format!("  {word}    {what}\n"));
        } else {
            out.push_str(&format!("  {word:<width$}{what}\n"));
        }
    }
}

/// The root help.
#[must_use]
pub fn root(inv: &Invocation) -> String {
    let width = 27.max(inv.cmd("top").chars().count() + 3);
    let mut out = String::from("A container engine that sleeps when idle.\n\n");
    out.push_str(&format!(
        "  {:<width$}the list (-a includes stopped)\n",
        inv.program()
    ));
    out.push_str(&format!(
        "  {:<width$}the live view (full screen)\n",
        inv.cmd("top")
    ));
    rows(&mut out, &CONTAINERS, width);
    if !inv.standalone() {
        rows(&mut out, &[SHARED], width);
    }
    out.push('\n');
    rows(&mut out, &ENGINE, width);
    out.push_str("\n  -o table|plain|json   --no-color\n");
    out.push_str(&format!(
        "  Docker's CLI works too: eval \"$({})\"\n",
        inv.cmd("shell-init")
    ));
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
            "A container engine that sleeps when idle.

  dzc                        the list (-a includes stopped)
  dzc top                    the live view (full screen)
  run IMAGE [CMD]            a new container (-d, -it, --rm, -p, -e, -v; all: run --help)
  ps · logs · exec           the list, a container's output, a command in it
  start · stop · restart     containers, by name
  sleep NAME                 asleep now: a connection wakes it (a stopped one stays off)
  rm · kill · inspect        remove one (-f if it runs), end one at once, or see it as JSON
  pull · images · rmi        fetch an image, what is here, and remove one
  volume ls|create|rm|cp     volumes: the list, a new one, remove, copy out to a folder
  open NAME · names          one in the browser, and every address they answer at

  engine start|stop|logs     the engine itself (and engine status)
  status [-w]                engine, last wake, disk, docker
  settings [NAME VALUE]      memory, cpus, warm, proxy, mirrors, insecure, addresses
  wake · sleep               the engine (sleep with no name; it asks while containers run)
  doctor [--quick]           checks, with the fix for each; --docker: what works with docker
  disk · clean [--dry-run]   what the disk holds, and reclaiming it
  env · context · default    pointing docker here (also shell-init)
  install [--previous]       set the engine up here (newer replaces older, one back kept)
  uninstall                  remove the engine; your data stays unless you say

  -o table|plain|json   --no-color
  Docker's CLI works too: eval \"$(dzc shell-init)\"
"
        );
        let doze = root(&Invocation::doze());
        assert!(doze.contains("  doze containers            the list (-a includes stopped)\n"));
        assert!(doze.contains("  off · on · reset NAME      one that projects share"));
        assert!(doze.contains("  doze containers top        the live view (full screen)\n"));
        assert!(doze.contains("eval \"$(doze containers shell-init)\""));
    }
}
