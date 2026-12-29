//! The command line, the same under `dzc` and under `doze containers`: the containers' verbs (Docker's words, in
//! `args/verbs.rs`) and the engine's. Its output is chosen with `-o` (table, plain, json), the `doze/v2` contract.

mod verbs;
mod volumes;

use clap::{Args, Subcommand, ValueEnum};
pub use verbs::{
    EngineCmd, ExecArgs, InspectArgs, KillArgs, Logs, Names, Ps, PullArgs, RmArgs, RmiArgs,
    RunArgs, Shared, SleepArgs, StopArgs, Tail,
};
pub use volumes::{VolumeCmd, Volumes};

/// How a command prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Output {
    /// For a person: aligned, coloured on a terminal (the default on one)
    Table,
    /// The same words without colour (the default when piped)
    Plain,
    /// One doze/v2 document on stdout (NDJSON for streams); errors as a document on stderr
    Json,
}

/// The shells `shell-init` writes for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ShellKind {
    Sh,
    Bash,
    Zsh,
    Fish,
}

/// The list, or one of the verbs.
#[derive(Debug, Args)]
pub struct Containers {
    /// How to print: table, plain or json (doze/v2)
    #[arg(
        short = 'o',
        long = "output",
        global = true,
        value_name = "format",
        value_enum
    )]
    pub output: Option<Output>,
    /// Exited containers too (the list)
    #[arg(short, long)]
    pub all: bool,
    #[command(subcommand)]
    pub command: Option<ContainersCmd>,
}

/// The verbs: the containers' own (Docker's words, so nothing else need be installed), then the engine's.
#[derive(Debug, Subcommand)]
pub enum ContainersCmd {
    /// Make a container from an image and start it: attached, or with -d in the background
    Run(Box<RunArgs>),
    /// The list (the same as the bare command; -a includes stopped)
    #[command(aliases = ["ls", "list"])]
    Ps(Ps),
    /// A container's output, from its kept log (never wakes it); -f follows
    Logs(Logs),
    /// Run a command in a running container (a sleeping one is woken)
    Exec(ExecArgs),
    /// Start stopped containers, or wake sleeping ones
    Start(Names),
    /// Stop containers (they do not wake on a connection until started again)
    Stop(StopArgs),
    /// Stop containers, then start them again
    Restart(StopArgs),
    /// Turn off containers that projects share: nothing wakes them until `on` (asks first)
    Off(Shared),
    /// Turn them on again; a connection wakes them
    On(Shared),
    /// Delete everything in containers that projects share; each starts empty (asks first)
    Reset(Shared),
    /// Remove containers (-f stops a running one first)
    Rm(RmArgs),
    /// End containers at once, with no time to finish; -s sends another signal
    Kill(KillArgs),
    /// Fetch an image, so the next run starts at once
    Pull(PullArgs),
    /// The images the engine holds
    Images,
    /// Remove images that no container uses, by name (clean removes them all)
    Rmi(RmiArgs),
    /// The volumes the engine holds: listed, made, removed, copied out to a folder
    #[command(visible_alias = "volumes")]
    Volume(Volumes),
    /// A container as the engine keeps it, as JSON
    Inspect(InspectArgs),
    /// The engine itself: `engine status`, `engine start`, `engine stop`, `engine logs`, `engine warm`
    #[command(subcommand)]
    Engine(EngineCmd),
    /// The engine: its state, the last wake, its disk, the Docker socket (never wakes it)
    Status(Watch),
    /// The engine's settings, said or changed: memory, cpus, warm, proxy, mirrors, insecure, addresses
    Settings(SettingsArgs),
    /// Every .doze name the containers answer at, and what each opens
    Names,
    /// Put containers to sleep now: each wakes on its next connection (a stopped one stays off). With none, the
    /// engine's VM sleeps, keeping the daemon (asks while containers are awake, unless --force)
    Sleep(SleepArgs),
    /// Wake the VM now, so the next container starts at once (the same as engine start)
    Wake,
    /// Check the engine and this machine for it, turn .doze names on or mend them, then run the real tests: a pull, a
    /// name lookup, a published port
    Doctor(ContainersDoctor),
    /// What the engine holds on disk, and what a clean would give back
    Disk,
    /// Give disk back: images no container uses, and volumes when named (--volumes)
    Clean(Clean),
    /// DOCKER_HOST for this engine, as lines for a .env (--host: the address alone)
    Env(EngineEnv),
    /// The line to eval in a shell's startup file so docker talks to this engine
    ShellInit(ShellInit),
    /// Make this engine the machine's default Docker socket, /var/run/docker.sock (--undo gives it back)
    Default(DefaultSocket),
    /// Add (or --remove) a Docker context named doze for this engine; the current context is never changed
    Context(DockerContext),
    /// Install the engine: on a Mac a launchd job that starts it on first use (no password), and .doze names if you
    /// say yes (one password); on Linux its package, or under /usr/local (one password)
    Install(InstallEngine),
    /// Remove the engine, keeping its images and volumes unless --delete-data; on a Mac its .doze names go too, when
    /// nothing else uses them
    Uninstall(UninstallEngine),
    /// Open a container by its .doze name in the browser (--url and -o json only print the address); its port
    /// when names do not reach it here
    Open(OpenContainer),
    /// The live view: every container as it changes, full screen, with keys for what can be done (looking
    /// never wakes the engine)
    Top,
}

impl ContainersCmd {
    /// The word typed.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            ContainersCmd::Run(_) => "run",
            ContainersCmd::Ps(_) => "ps",
            ContainersCmd::Logs(_) => "logs",
            ContainersCmd::Exec(_) => "exec",
            ContainersCmd::Start(_) => "start",
            ContainersCmd::Stop(_) => "stop",
            ContainersCmd::Restart(_) => "restart",
            ContainersCmd::Off(_) => "off",
            ContainersCmd::On(_) => "on",
            ContainersCmd::Reset(_) => "reset",
            ContainersCmd::Rm(_) => "rm",
            ContainersCmd::Kill(_) => "kill",
            ContainersCmd::Pull(_) => "pull",
            ContainersCmd::Images => "images",
            ContainersCmd::Rmi(_) => "rmi",
            ContainersCmd::Volume(_) => "volume",
            ContainersCmd::Inspect(_) => "inspect",
            ContainersCmd::Engine(e) => e.name(),
            ContainersCmd::Status(_) => "status",
            ContainersCmd::Settings(_) => "settings",
            ContainersCmd::Names => "names",
            ContainersCmd::Sleep(_) => "sleep",
            ContainersCmd::Wake => "wake",
            ContainersCmd::Doctor(_) => "doctor",
            ContainersCmd::Disk => "disk",
            ContainersCmd::Clean(_) => "clean",
            ContainersCmd::Env(_) => "env",
            ContainersCmd::ShellInit(_) => "shell-init",
            ContainersCmd::Default(_) => "default",
            ContainersCmd::Context(_) => "context",
            ContainersCmd::Install(_) => "install",
            ContainersCmd::Uninstall(_) => "uninstall",
            ContainersCmd::Top => "top",
            ContainersCmd::Open(_) => "open",
        }
    }
}

#[derive(Debug, Args)]
pub struct InstallEngine {
    /// Show what would be downloaded and the script root would run; change nothing
    #[arg(long)]
    pub dry_run: bool,
    /// Install from a release file already here (Linux: .tar.gz, .deb or .rpm) or an engine set's folder (macOS)
    #[arg(long, value_name = "FILE")]
    pub from: Option<std::path::PathBuf>,
    /// macOS: go back to the engine before this one (one step back is kept after an update)
    #[arg(long, conflicts_with = "from")]
    pub previous: bool,
}

#[derive(Debug, Args)]
pub struct UninstallEngine {
    /// Delete the engine's data too: every image, volume and container (asks for the word typed)
    #[arg(long)]
    pub delete_data: bool,
    /// Stop running containers without asking; with -y and --delete-data, delete without the typed word
    #[arg(long)]
    pub force: bool,
    /// Show what would be removed and what would stay; change nothing
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct Watch {
    /// Keep it on screen and redraw it as the engine changes (Ctrl-C to stop)
    #[arg(short, long)]
    pub watch: bool,
}

#[derive(Debug, Args)]
pub struct WarmTime {
    /// The new window; without one, the window in force is said
    pub time: Option<String>,
}

#[derive(Debug, Args)]
pub struct SettingsArgs {
    /// The setting to change; without one, every setting is said
    #[command(subcommand)]
    pub what: Option<Setting>,
}

#[derive(Debug, Subcommand)]
pub enum Setting {
    /// The most memory all containers together may use: 8g, 6144m, or auto (sized for this machine). Takes hold
    /// when the VM next wakes
    Memory {
        /// The ceiling
        size: String,
    },
    /// The most CPUs the containers may use: a number, auto (sized for this machine) or all. Takes hold when the
    /// VM next wakes
    Cpus {
        /// How many
        count: String,
    },
    /// How long the VM stays up after its last container stops: 5m, 30m, 1h, off, always
    Warm(WarmTime),
    /// The proxy that pulls and pushes go through: a URL, system (what this machine is set to) or off
    Proxy(ProxyArgs),
    /// Mirrors of Docker Hub, tried in order before it: the whole list, or none
    Mirrors {
        #[arg(required = true, help = "Each as a URL (https://mirror.example.com)")]
        urls: Vec<String>,
    },
    /// Registries reached without a certificate that checks out, or over plain http: the whole list, or none
    Insecure {
        #[arg(required = true, help = "Each as host[:port]")]
        hosts: Vec<String>,
    },
    /// The private range new networks take their addresses from: a CIDR (10.210.0.0/16), or default
    Addresses {
        /// The range
        range: String,
    },
}

#[derive(Debug, Clone, Args)]
pub struct ProxyArgs {
    #[arg(help = "A URL (http://proxy.example.com:3128), system, or off")]
    pub proxy: Option<String>,
    /// A different proxy for https
    #[arg(long, value_name = "URL")]
    pub https: Option<String>,
    /// Hosts, domains (.example.com) and ranges reached directly, with commas; none empties the list
    #[arg(long, value_name = "LIST")]
    pub bypass: Option<String>,
    /// Give new containers the proxy as HTTP_PROXY, HTTPS_PROXY and NO_PROXY
    #[arg(long, value_name = "yes|no", value_parser = clap::builder::BoolishValueParser::new())]
    pub containers: Option<bool>,
}

#[derive(Debug, Args)]
pub struct OpenContainer {
    /// The container: its name, its .doze name, or the start of its id
    pub container: String,
    /// Print the address instead of opening it
    #[arg(long)]
    pub url: bool,
}

#[derive(Debug, Args)]
pub struct Force {
    /// Stop the containers that are awake first instead of asking
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct ContainersDoctor {
    /// Only the checks that start nothing (no VM, no pull, no container)
    #[arg(long)]
    pub quick: bool,
    /// What works with a stock docker CLI, what is not checked yet and what is refused; starts nothing
    #[arg(long, conflicts_with = "quick")]
    pub docker: bool,
}

#[derive(Debug, Args)]
pub struct EngineLogs {
    /// Keep printing as lines are written, across the log's rotation (Ctrl-C to stop)
    #[arg(short, long)]
    pub follow: bool,
    /// How many lines from the end (default 200)
    #[arg(short = 'n', long, value_name = "n")]
    pub tail: Option<usize>,
}

#[derive(Debug, Args)]
pub struct Clean {
    /// Show what would go; remove nothing
    #[arg(long)]
    pub dry_run: bool,
    /// Volumes no container mounts go too (asks for the word typed; -y alone never deletes them)
    #[arg(long)]
    pub volumes: bool,
    /// With -y and --volumes: delete the volumes without the typed confirmation
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct EngineEnv {
    /// Only the address (unix://…), for a script
    #[arg(long)]
    pub host: bool,
}

#[derive(Debug, Args)]
pub struct ShellInit {
    /// The shell to write for (default: from $SHELL)
    #[arg(long, value_enum)]
    pub shell: Option<ShellKind>,
}

#[derive(Debug, Args)]
pub struct DefaultSocket {
    /// Give /var/run/docker.sock back as it was before
    #[arg(long)]
    pub undo: bool,
    /// Say what would change; change nothing
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct DockerContext {
    /// Remove the doze context (only the one doze made)
    #[arg(long)]
    pub remove: bool,
    /// Show what would be written; write nothing
    #[arg(long)]
    pub dry_run: bool,
}
