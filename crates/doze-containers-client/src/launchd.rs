//! The engine as a per-user launchd job on macOS: launchd holds the engine's socket and starts `doze-containerd`
//! on the first connection, so nothing of the engine runs until something connects, and the daemon may exit when
//! idle.
//!
//! Pure: the job's names and its plist. Installing it (the plans, carrying them out) is `doze-containers-cli`'s,
//! the one installer both front doors share (`dzc install`, `doze containers install`); taking the socket launchd
//! holds is the engine's (`doze-containerd --launchd`). Both take the names from here, so the job one writes is
//! the job the other reads (`docs/port/containers/PACKAGING.md` in doze-dev/doze-containers, section 4).

use std::path::{Path, PathBuf};

use crate::dirs::{CONTROL_SOCKET, DOCKER_SOCKET, Dirs, fnv1a};

mod daemon;
#[cfg(test)]
mod tests;

pub use daemon::{DAEMON, DAEMON_BEFORE, daemon_in};

/// The job's label for Doze's default home (`~/.doze`). Another home has [`label_for`]'s.
pub const LABEL: &str = "dev.doze.containers";
/// The name of the job's one `Sockets` entry: what the daemon asks launchd for.
pub const SOCKET_NAME: &str = "Listener";

/// The job's label for `home`: [`LABEL`] for the default home (`<user_home>/.doze`), else [`LABEL`] with a hash
/// of the home after it, so that a test's or a second home's engine never takes the person's job. The hash is
/// the run directory's (FNV-1a over the path's bytes, 16 hex digits; `crate::dirs`).
#[must_use]
pub fn label_for(home: &Path, user_home: &Path) -> String {
    if home == user_home.join(".doze") {
        return LABEL.to_owned();
    }
    format!("{LABEL}.{:016x}", fnv1a(home))
}

/// Where a user's launchd job is written: `<user_home>/Library/LaunchAgents/<label>.plist`.
#[must_use]
pub fn agent_file(user_home: &Path, label: &str) -> PathBuf {
    user_home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{label}.plist"))
}

/// The launchd domain of a logged-in user: `gui/<uid>`. No password is asked for it.
#[must_use]
pub fn domain(uid: u32) -> String {
    format!("gui/{uid}")
}

/// One launchd job: the engine's daemon, started by a connection to its socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// Its label.
    pub label: String,
    /// The daemon.
    pub program: PathBuf,
    /// The daemon's arguments, after its own name.
    pub arguments: Vec<String>,
    /// The socket launchd listens on for it: `RUN/engine.sock`.
    pub socket: PathBuf,
}

impl Job {
    /// The engine's job for `home` (Doze's home), run from the engine copy in `engine` (the versioned directory
    /// `doze containers install` made: the daemon, under the name that copy has it by, the helper, the kernel,
    /// the initramfs and their manifest). `tmp` is the per-user temporary directory, for a run directory whose
    /// socket path would be too long under the home. The run directory is passed to the daemon outright, so
    /// that the path launchd listens on and the one the daemon believes in are one whatever `TMPDIR` launchd
    /// gives it.
    #[must_use]
    pub fn engine(home: &Path, user_home: &Path, tmp: &Path, engine: &Path) -> Self {
        let dirs = Dirs::under(home, tmp);
        let text = |path: &Path| path.display().to_string();
        Self {
            label: label_for(home, user_home),
            program: daemon_in(engine),
            arguments: vec![
                "--launchd".to_owned(),
                "--home".to_owned(),
                text(home),
                "--run".to_owned(),
                text(&dirs.run),
                "--assets".to_owned(),
                text(engine),
            ],
            socket: dirs.run.join(CONTROL_SOCKET),
        }
    }

    /// The run directory: where the socket is.
    #[must_use]
    pub fn run_dir(&self) -> PathBuf {
        self.socket
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    /// The Docker socket's name beside the engine's: a link to it, since one accept loop serves both protocols.
    #[must_use]
    pub fn docker_link(&self) -> PathBuf {
        self.run_dir().join(DOCKER_SOCKET)
    }

    /// The job's property list, as launchd reads it.
    ///
    /// - `Sockets`: one entry, [`SOCKET_NAME`], a Unix stream socket at [`Job::socket`], mode 0600 (384): the
    ///   user's alone. launchd makes it when the job is bootstrapped and starts the daemon on a connection.
    /// - No `RunAtLoad` and no `KeepAlive`: nothing runs until something connects, and a daemon that exits idle
    ///   stays gone.
    /// - `ThrottleInterval` 1: launchd's default holds a job that exited back for 10 s, which a connection right
    ///   after an idle exit would wait out.
    /// - `AbandonProcessGroup`: launchd otherwise kills the job's process group when the daemon exits, and the
    ///   VM's helper must outlive the daemon (inferred from launchd's rule; the machine test checks it).
    /// - `ProcessType` `Background`: not an app the person is looking at.
    #[must_use]
    pub fn plist(&self) -> String {
        let mut arguments = format!(
            "\t\t<string>{}</string>\n",
            xml(&self.program.display().to_string())
        );
        for argument in &self.arguments {
            arguments.push_str(&format!("\t\t<string>{}</string>\n", xml(argument)));
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
             \t<key>Label</key>\n\
             \t<string>{label}</string>\n\
             \t<key>ProgramArguments</key>\n\
             \t<array>\n\
             {arguments}\
             \t</array>\n\
             \t<key>Sockets</key>\n\
             \t<dict>\n\
             \t\t<key>{SOCKET_NAME}</key>\n\
             \t\t<dict>\n\
             \t\t\t<key>SockPathName</key>\n\
             \t\t\t<string>{socket}</string>\n\
             \t\t\t<key>SockPathMode</key>\n\
             \t\t\t<integer>384</integer>\n\
             \t\t</dict>\n\
             \t</dict>\n\
             \t<key>ThrottleInterval</key>\n\
             \t<integer>1</integer>\n\
             \t<key>AbandonProcessGroup</key>\n\
             \t<true/>\n\
             \t<key>ProcessType</key>\n\
             \t<string>Background</string>\n\
             </dict>\n\
             </plist>\n",
            label = xml(&self.label),
            socket = xml(&self.socket.display().to_string()),
        )
    }
}

/// Text as XML character data.
fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}
