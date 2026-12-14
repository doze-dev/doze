//! What to say of a server that listens on its container's loopback alone (`ContainerView::loopback_only`): only a
//! program inside the container reaches it, and it is started on 0.0.0.0 to be reached from outside. Dev servers
//! bind 127.0.0.1 by default (Vite, Flask, Next.js, Jupyter), so for the well-known ones the switch that does it is
//! named, from a rule table tried in order, the way [`crate::why_read`] reads logs.
//!
//! A rule matches on a word of the container's own command (its entrypoint and command as made, when it named them),
//! or else on the server's default port when that port is its own (5173 is Vite's; 3000, 5000, 8000 and 8080 are
//! everyone's and match nothing). The words say "for Vite", never "this is Vite": a port alone does not prove it.

use doze_containers_proto::control::ContainerView;

/// One well-known server and how it is started on every address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Server {
    /// Its name as people say it.
    pub name: &'static str,
    /// Words of a command line that run it (the program, or a subcommand only it has).
    pub words: &'static [&'static str],
    /// Its default port, when no other common server uses it.
    pub port: Option<u16>,
    /// What starts it on every address; `{port}` is the port it listens on.
    pub switch: &'static str,
}

/// The rules, in the order they are tried: the more particular first.
pub const SERVERS: [Server; 14] = [
    server("Vite", &["vite"], Some(5173), "--host"),
    server("Astro", &["astro"], Some(4321), "--host"),
    server("Next.js", &["next"], None, "-H 0.0.0.0"),
    server("Angular", &["ng"], Some(4200), "--host 0.0.0.0"),
    server(
        "webpack",
        &["webpack", "webpack-dev-server"],
        None,
        "--host 0.0.0.0",
    ),
    server("Flask", &["flask"], None, "--host 0.0.0.0"),
    server("Django", &["runserver"], None, "runserver 0.0.0.0:{port}"),
    server("Uvicorn", &["uvicorn"], None, "--host 0.0.0.0"),
    server("Gunicorn", &["gunicorn"], None, "--bind 0.0.0.0:{port}"),
    server("Rails", &["rails"], None, "-b 0.0.0.0"),
    server(
        "Jupyter",
        &["jupyter", "jupyter-lab", "jupyter-notebook"],
        Some(8888),
        "--ip 0.0.0.0",
    ),
    server(
        "Streamlit",
        &["streamlit"],
        Some(8501),
        "--server.address 0.0.0.0",
    ),
    server("Hugo", &["hugo"], Some(1313), "--bind 0.0.0.0"),
    server(
        "Node's inspector",
        &[],
        Some(9229),
        "--inspect=0.0.0.0:9229",
    ),
];

const fn server(
    name: &'static str,
    words: &'static [&'static str],
    port: Option<u16>,
    switch: &'static str,
) -> Server {
    Server {
        name,
        words,
        port,
        switch,
    }
}

/// The well-known server `port` of `c` is likely to be, and its switch for that port: by a word of its command
/// first, then by the port.
#[must_use]
pub fn server_of(c: &ContainerView, port: u16) -> Option<(&'static str, String)> {
    let words = command_words(c);
    let by_word = SERVERS
        .iter()
        .find(|s| s.words.iter().any(|w| words.iter().any(|x| x == w)));
    by_word
        .or_else(|| SERVERS.iter().find(|s| s.port == Some(port)))
        .map(|s| (s.name, s.switch.replace("{port}", &port.to_string())))
}

/// The words of its own command line, lower case, each path cut to its last part (`/usr/bin/flask` is `flask`,
/// `node_modules/.bin/vite` is `vite`). Empty when it runs its image's own command, which the view does not have.
fn command_words(c: &ContainerView) -> Vec<String> {
    let r = &c.request;
    r.entrypoint
        .iter()
        .chain(r.command.iter())
        .flatten()
        .flat_map(|arg| arg.split_whitespace())
        .map(|w| w.rsplit('/').next().unwrap_or(w).to_ascii_lowercase())
        .collect()
}

/// What a page says after "Listening on 5173": where it listens, that nothing outside reaches it, and what would.
#[must_use]
pub fn said(c: &ContainerView, port: u16) -> String {
    let how = match server_of(c, port) {
        Some((name, switch)) => format!(" (for {name}, {switch})"),
        None => String::new(),
    };
    format!(
        "inside the container only (127.0.0.1): nothing outside it reaches this. Start the server on 0.0.0.0{how}."
    )
}

/// The row's reason beside a running container whose every listening port is on its loopback alone.
pub const REASON: &str = "listens on loopback only";

/// Whether everything it listens on is on its loopback alone: it listens, and nothing outside reaches any of it.
#[must_use]
pub fn alone(c: &ContainerView) -> bool {
    c.listening.as_ref().is_some_and(Vec::is_empty)
        && c.loopback_only.as_ref().is_some_and(|l| !l.is_empty())
}

#[cfg(test)]
#[path = "loopback_tests.rs"]
mod tests;
