//! The containers' own verbs, as Docker's CLI spells them, so a person with only Doze (or only doze-containers) runs
//! containers without installing Docker's: `run`, `ps`, `logs`, `exec`, `start`, `stop`, `restart`, `rm`, `pull`,
//! `images`, `inspect`. Only the common flags; everything else is still Docker's, through its own CLI.

use clap::Args;

/// `run [flags] IMAGE [COMMAND…]`.
#[derive(Debug, Args)]
#[command(override_usage = "run [OPTIONS] <image> [command]...")]
pub struct RunArgs {
    /// Start it in the background and say so; do not wait for it
    #[arg(short, long)]
    pub detach: bool,
    /// Keep standard input open and send it to the container
    #[arg(short, long)]
    pub interactive: bool,
    /// Give it a terminal
    #[arg(short, long)]
    pub tty: bool,
    /// Remove it once it exits
    #[arg(long)]
    pub rm: bool,
    /// Its name (the engine picks one otherwise)
    #[arg(long, value_name = "name")]
    pub name: Option<String>,
    /// Publish a port: host:container, or ip:host:container, with /udp for UDP
    #[arg(short, long = "publish", value_name = "port")]
    pub publish: Vec<String>,
    /// Set a variable: NAME=value, or NAME to pass this shell's
    #[arg(short, long = "env", value_name = "var")]
    pub env: Vec<String>,
    /// Set the variables of a file: NAME=value a line, or NAME to pass this shell's (-e wins over it)
    #[arg(long = "env-file", value_name = "file")]
    pub env_file: Vec<String>,
    /// Mount a volume or a folder: name:/path, /host/path:/path, or /path (add :ro to make it read-only)
    #[arg(short, long = "volume", value_name = "mount")]
    pub volume: Vec<String>,
    /// A label: key=value
    #[arg(short, long = "label", value_name = "label")]
    pub label: Vec<String>,
    /// The network it is on: one you made, bridge, host, none, or container:NAME
    #[arg(long, visible_alias = "net", value_name = "network")]
    pub network: Vec<String>,
    /// The most memory it may use: 512m, 2g
    #[arg(short, long, value_name = "size")]
    pub memory: Option<String>,
    /// The most CPUs it may use: 2, 0.5
    #[arg(long, value_name = "count")]
    pub cpus: Option<String>,
    /// Its restart policy.
    #[arg(
        long,
        value_name = "policy",
        help = "When it starts again by itself: no, on-failure[:times], always, unless-stopped"
    )]
    pub restart: Option<String>,
    /// The working directory inside it
    #[arg(short, long = "workdir", value_name = "dir")]
    pub workdir: Option<String>,
    /// The user to run as: name, uid, or uid:gid
    #[arg(short, long, value_name = "user")]
    pub user: Option<String>,
    /// Run this instead of the image's entrypoint
    #[arg(long, value_name = "program")]
    pub entrypoint: Option<String>,
    /// The image, then the command and its arguments (the image's when none): what follows the image is the
    /// container's, flags too
    // One list, so that `run postgres -e` is not read as a flag of `run`.
    #[arg(required = true, trailing_var_arg = true, value_names = ["image", "command"], num_args = 1..)]
    pub words: Vec<String>,
}

impl RunArgs {
    /// The image.
    #[must_use]
    pub fn image(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    /// The command and its arguments; empty: the image's.
    #[must_use]
    pub fn command(&self) -> &[String] {
        self.words.get(1..).unwrap_or_default()
    }
}

/// `ps [-a]`.
#[derive(Debug, Args)]
pub struct Ps {
    /// Stopped containers too
    #[arg(short, long)]
    pub all: bool,
}

/// How much of the end of a log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tail {
    All,
    Last(u64),
}

/// `all`, or a number; one below zero is all of it, as with Docker.
fn tail(said: &str) -> Result<Tail, String> {
    match said.parse::<i64>() {
        Ok(n) => Ok(u64::try_from(n).map_or(Tail::All, Tail::Last)),
        Err(_) if said == "all" => Ok(Tail::All),
        Err(_) => Err("a number of lines, or all".to_owned()),
    }
}

/// `logs [-f] [-n N] NAME`; with no name, what the engine's log was before (`engine logs`).
#[derive(Debug, Args)]
pub struct Logs {
    /// Keep printing as it writes (Ctrl-C to stop)
    #[arg(short, long)]
    pub follow: bool,
    /// How many lines from the end, or `all`
    #[arg(short = 'n', long, value_name = "n", allow_negative_numbers = true, value_parser = tail)]
    pub tail: Option<Tail>,
    /// Only what came since: a time ago (10m, 1h30m), or a date or time (2026-12-29T09:00)
    #[arg(long, value_name = "when")]
    pub since: Option<String>,
    /// The time each line was written, in front of it
    #[arg(short, long)]
    pub timestamps: bool,
    /// The container: its name, or the start of its id
    pub container: Option<String>,
}

/// `exec [-it] NAME COMMAND…`.
#[derive(Debug, Args)]
pub struct ExecArgs {
    /// Keep standard input open and send it to the command
    #[arg(short, long)]
    pub interactive: bool,
    /// Give it a terminal
    #[arg(short, long)]
    pub tty: bool,
    /// Set a variable: NAME=value, or NAME to pass this shell's
    #[arg(short, long = "env", value_name = "var")]
    pub env: Vec<String>,
    /// The working directory inside it
    #[arg(short, long = "workdir", value_name = "dir")]
    pub workdir: Option<String>,
    /// The user to run as
    #[arg(short, long, value_name = "user")]
    pub user: Option<String>,
    /// The container
    pub container: String,
    /// The command and its arguments
    #[arg(
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "command"
    )]
    pub command: Vec<String>,
}

/// `start NAME…`; with none, what `start` was before (`engine start`).
#[derive(Debug, Args)]
pub struct Names {
    /// The containers: names, or the starts of ids
    #[arg(value_name = "container")]
    pub names: Vec<String>,
}

/// `stop NAME…` and `restart NAME…`.
#[derive(Debug, Args)]
pub struct StopArgs {
    /// Seconds to wait for it to stop before it is killed (its own setting otherwise)
    #[arg(short = 't', long = "time", value_name = "seconds")]
    pub time: Option<u32>,
    /// The engine's flag, from before `stop` stopped containers: said, with `engine stop --force`
    #[arg(long, hide = true)]
    pub force: bool,
    /// The containers
    #[arg(value_name = "container")]
    pub names: Vec<String>,
}

/// `off NAME…`, `on NAME…` and `reset NAME…`: containers that projects share.
#[derive(Debug, Args)]
pub struct Shared {
    /// The shared containers, by name (`shared_name`, or the one made from the image: postgres-18)
    #[arg(required = true, value_name = "container")]
    pub names: Vec<String>,
}

/// `sleep [NAME…]`: containers put to sleep now; with none, the engine.
#[derive(Debug, Args)]
pub struct SleepArgs {
    /// With no container: stop the containers that are awake first instead of asking
    #[arg(long)]
    pub force: bool,
    /// The containers: names, .doze names, or the starts of ids (none: the engine)
    #[arg(value_name = "container")]
    pub names: Vec<String>,
}

/// `rm [-f] [-v] NAME…`.
#[derive(Debug, Args)]
pub struct RmArgs {
    /// Stop it first if it runs
    #[arg(short, long)]
    pub force: bool,
    /// Its unnamed volumes go too (of one that projects share: every volume it has)
    #[arg(short, long)]
    pub volumes: bool,
    /// The containers
    #[arg(required = true, value_name = "container")]
    pub names: Vec<String>,
}

/// `kill [-s SIGNAL] NAME…`.
#[derive(Debug, Args)]
pub struct KillArgs {
    /// The signal to send in place of KILL: HUP, INT, USR1
    #[arg(short, long, value_name = "signal", default_value = "KILL")]
    pub signal: String,
    /// The containers
    #[arg(required = true, value_name = "container")]
    pub names: Vec<String>,
}

/// `rmi IMAGE…`.
#[derive(Debug, Args)]
pub struct RmiArgs {
    /// The images: names, or the starts of digests
    #[arg(required = true, value_name = "image")]
    pub images: Vec<String>,
}

/// `pull IMAGE`.
#[derive(Debug, Args)]
pub struct PullArgs {
    /// For another processor than this machine's: `linux/amd64`, `linux/arm64`
    #[arg(long, value_name = "platform")]
    pub platform: Option<doze_containers_client::control::Platform>,
    /// The image: `nginx`, `redis:8`, `ghcr.io/owner/name:tag`
    pub image: String,
}

/// `inspect NAME…`.
#[derive(Debug, Args)]
pub struct InspectArgs {
    /// The containers
    #[arg(required = true, value_name = "container")]
    pub names: Vec<String>,
}

/// `engine start|stop|logs|status`: the engine itself.
#[derive(Debug, clap::Subcommand)]
pub enum EngineCmd {
    /// The engine: its state, the last wake, its disk, the Docker socket (never wakes it)
    Status(super::Watch),
    /// Wake the engine's VM now, so the next container starts at once
    Start,
    /// Stop the engine: the VM, then the daemon (asks while containers are awake, unless --force)
    Stop(super::Force),
    /// The engine's own log: the daemon, the VM's boot, the agent (not containers' output)
    Logs(super::EngineLogs),
    /// How long the VM stays up after its last container stops: said, or set (5m, 30m, 1h, off, always)
    Warm(super::WarmTime),
}

impl EngineCmd {
    /// The word typed after `engine`.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            EngineCmd::Status(_) => "engine status",
            EngineCmd::Start => "engine start",
            EngineCmd::Stop(_) => "engine stop",
            EngineCmd::Logs(_) => "engine logs",
            EngineCmd::Warm(_) => "engine warm",
        }
    }
}
