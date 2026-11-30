//! doze-kafka: a Kafka broker for local development.

mod cli;
mod control;
mod data;
mod descriptors;
mod duration;
#[cfg(feature = "console")]
mod facts;
mod logging;
#[cfg(feature = "module")]
mod module;
#[cfg(feature = "registry")]
mod registry;
mod run;
#[cfg(feature = "console")]
mod web;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches};

/// This build's version, as `--version` says it: `DOZE_KAFKA_VERSION` at build time (the release workflow sets it from
/// the tag), else the crate's.
pub(crate) const VERSION: &str = match option_env!("DOZE_KAFKA_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// `Parser::parse`, taken apart: the matches say which flags were given, which Settings shows.
fn parse() -> (cli::Args, run::Flags) {
    let mut cmd = cli::Args::command();
    let matches = cmd.get_matches_mut();
    let args = cli::Args::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    #[cfg(feature = "console")]
    let flags = facts::flags(&cmd, &matches);
    #[cfg(not(feature = "console"))]
    #[allow(clippy::let_unit_value)]
    let flags = ();
    (args, flags)
}

fn main() -> std::process::ExitCode {
    // A flush on macOS is fsync(2), not F_FULLFSYNC: it keeps a write through a crash of the broker or of macOS and does not
    // empty the drive's cache for every program on the machine once per acks=all produce. A power cut can lose what the
    // drive had not yet written (weight.md, "A flush per produce on macOS").
    kafka_storage::fs::full_flush(false);
    // Started by doze as its kafka module (`kafka-plugin`), or as `doze-kafka module`.
    #[cfg(feature = "module")]
    if module::invoked() {
        return module::run();
    }
    // `doze-kafka data`: what is using the disk, and giving it back.
    if data::invoked() {
        return data::run();
    }
    match broker() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // What returning the error from `main` prints, and its exit code.
        Err(e) => {
            eprintln!("Error: {e:?}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn broker() -> Result<()> {
    let (args, flags) = parse();
    // A configuration that cannot start exits 2, as a bad flag does (clap's own code), before anything is opened.
    if let Err(e) = logging::init(&args) {
        eprintln!("Error: {e}");
        std::process::exit(2);
    }
    let mut settings = match args.settings() {
        Ok(settings) => settings,
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(2);
        }
    };
    let descriptors = descriptors::raise();
    // Every connection that may be open holds a descriptor, the console's included (a stream is one).
    let connections = descriptors::connections(&settings);
    let open = descriptors::open_partitions(
        settings.broker.max_open_partitions,
        descriptors,
        connections,
    );
    if open != settings.broker.max_open_partitions {
        tracing::info!(
            "keeping at most {open} partitions open (the limit on open files is {descriptors})"
        );
        settings.broker.max_open_partitions = open;
    }
    settings.broker.max_open_descriptors = descriptors::open_files(descriptors, connections);
    if let Some(sasl) = &settings.server.sasl {
        let offered: Vec<_> = sasl.offered().iter().map(|m| m.name()).collect();
        tracing::info!(
            mechanisms = %offered.join(","),
            configured_users = sasl.user_count(),
            "SASL is on: clients must log in"
        );
    }
    #[cfg(feature = "tls")]
    if let Some(tls) = &settings.server.tls {
        // The certificate's file, never the key's content (nor the key file's name: it says nothing a log needs).
        tracing::info!(cert = %tls.cert_file().display(), "TLS is on: clients must connect with TLS (1.2 or newer)");
    }
    warn_ignored(&args);
    for warning in &settings.warnings {
        tracing::warn!("{warning}");
    }
    tracing::debug!(
        console = settings.console.enabled,
        wanted = ?settings.console.addr,
        prefix = %settings.console.prefix,
        allow_hosts = ?settings.console.allow_hosts,
        unprotected = settings.console.unprotected,
        "console flags"
    );
    // The blocking pool takes what may block: flushes, cold reads, opening partitions, the chores. The hot path does not
    // use it (weight.md, "Hand-offs on the hot path"), so it is small: at most 64 threads (tokio's default is 512, which
    // only a storm of cold reads would reach, each a thread), and one idle for 5 s goes (not 10), so a burst's threads
    // are gone soon after it.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(args.worker_threads)
        .max_blocking_threads(64)
        .thread_keep_alive(std::time::Duration::from_secs(5))
        .thread_name("doze-kafka")
        .enable_all()
        .build()?;
    // (In a build without the console this is the unit value: there is nothing to bind.)
    #[cfg_attr(not(feature = "console"), allow(clippy::let_unit_value))]
    let console = bind_console(&runtime, &settings);
    #[cfg_attr(not(feature = "registry"), allow(clippy::let_unit_value))]
    let registry = bind_registry(&runtime, &settings);
    let _lock = doze_runtime::DataDirLock::take(&args.data_dir, "doze-kafka")?;
    runtime.block_on(run::serve(settings, (console, registry), flags))
}

/// Says which flags were given to parts this build does not have.
fn warn_ignored(args: &cli::Args) {
    for flag in args.ignored() {
        if flag.starts_with("--schema-registry") {
            tracing::warn!(
                "{flag} is accepted and ignored: this build has no schema registry (it is built without the `registry` feature)"
            );
        } else if flag.starts_with("--console") {
            tracing::warn!(
                "{flag} is accepted and ignored: this build has no console (it is built without the `console` feature)"
            );
        } else {
            tracing::warn!("{flag} is accepted and ignored");
        }
    }
}

/// The console's address is had before anything is created, the data directory and its lock file included: one the
/// operator chose that cannot be bound stops the start with exit 2, as every start that cannot be honoured does.
#[cfg(feature = "console")]
fn bind_console(runtime: &tokio::runtime::Runtime, settings: &cli::Settings) -> run::ConsoleBound {
    match runtime.block_on(web::bind(&settings.console)) {
        Ok(bound) => bound,
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(2);
        }
    }
}

/// A build without the console binds none.
#[cfg(not(feature = "console"))]
fn bind_console(_: &tokio::runtime::Runtime, _: &cli::Settings) -> run::ConsoleBound {}

/// The registry's address is had before anything is created, as the console's is: one the operator chose that cannot be bound
/// stops the start with exit 2.
#[cfg(feature = "registry")]
fn bind_registry(
    runtime: &tokio::runtime::Runtime,
    settings: &cli::Settings,
) -> run::RegistryBound {
    match runtime.block_on(registry::bind(&settings.registry)) {
        Ok(bound) => bound,
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(2);
        }
    }
}

/// A build without the registry binds none.
#[cfg(not(feature = "registry"))]
fn bind_registry(_: &tokio::runtime::Runtime, _: &cli::Settings) -> run::RegistryBound {}
