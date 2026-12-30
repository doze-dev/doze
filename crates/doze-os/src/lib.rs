//! Every operating-system difference doze has, behind one portable API.
//!
//! No other crate in the workspace contains `#[cfg(unix)]` or `#[cfg(windows)]`, and this is the only crate allowed
//! `unsafe`: Win32 calls, the async-signal-safe fork hooks and signal handling, launchd's socket calls, FSEvents,
//! libproc and sysctl reads of processes ([`meters`]), and this process's own footprint (`proc_pid_rusage`, [`usage`]).
//! Each `unsafe` block does one thing and says why it is sound, and each is wrapped in a safe function.
//!
//! - [`after_restart`]: bring projects back at the next login (a LaunchAgent, a systemd user unit, an XDG entry), likewise.
//! - [`answer`]: run a program for what it prints, with a limit on how long it may take.
//! - [`autostart`]: open the desktop app at login (a LaunchAgent, an XDG entry), in a folder the caller names.
//! - [`channel`]: the control channel to a module process, including handing it a client connection.
//! - [`tree`]: a process and everything it starts, stopped gently or killed, and gone when doze is gone.
//! - [`privilege`]: never run engines with administrator rights.
//! - [`process`]: whether a process is still there, killing a recorded one, how one ended.
//! - [`signal`]: being asked to stop (SIGTERM, CTRL_BREAK).
//! - [`which`]: find a program on `PATH` without a shell.
//! - [`shell_env`]: the person's `PATH` from their login shell, when doze was started without it (at login).
//! - [`fs`]: locks between processes, owner-only directories, cloning a data directory.
//! - [`copying`]: a backup or a restore in a doze home, against an uninstall of it.
//! - [`home`]: where doze keeps its state.
//! - [`net`]: dial an engine's backend, a Unix socket or loopback TCP, as one stream type.
//! - [`start`]: make a program to start, which gets none of this process's open files.
//! - [`notice`]: being told by the system that something under some folders changed.
//! - [`detach`]: start the daemon so it outlives its starter (and can still stop engines gently).
//! - [`dotenv`]: what a `.env` file sets.
//! - [`foreground`]: run a command in the foreground as a job-control shell does (its signals, the terminal).
//! - [`local`]: the daemon's control socket as blocking I/O, for clients that run no async runtime.
//! - [`local_async`]: the same socket served on a tokio runtime (the daemon's side).
//! - `ui` (feature `ui`): the desktop app's menu-bar item and Dock badge.
//! - [`browse`]: open a web page in the person's browser.
//! - [`pty`]: a pseudo-terminal, for tests that must see what a person sees.
//! - [`reader`]: whether anyone still reads this process's standard output.
//! - [`terminal`]: the size of this process's terminal, asked of the system alone.
//! - [`interrupt`]: Ctrl-C and SIGTERM as a flag a blocking command checks, so a follow ends cleanly.
//! - [`meters`]: what a process and the ones under it cost (resident memory, CPU).
//! - [`listener`]: whether the program that listens at a port is one of a tree's.
//! - [`usage`]: what this process costs (its memory footprint, its CPU time), for the app's status line.

pub mod after_restart;
pub mod answer;
pub mod autostart;
pub mod browse;
pub mod channel;
pub mod copying;
pub mod detach;
pub mod dotenv;
pub mod foreground;
pub mod fs;
pub mod guard;
pub mod home;
pub mod identity;
pub mod interrupt;
#[cfg(unix)]
pub mod launchd;
pub mod listener;
pub mod local_async;
pub mod log_line;
pub mod meters;
pub mod net;
pub mod notice;
pub mod privilege;
pub mod process;
pub mod pty;
pub mod reader;
pub mod shell_env;
pub mod signal;
pub mod start;
pub mod task;
pub mod terminal;
pub mod tree;
#[cfg(feature = "ui")]
pub mod ui;
pub mod usage;
pub mod which;

pub use doze_local as local;

#[cfg(windows)]
mod winsec;
#[cfg(windows)]
mod winsock;
