//! In-process runs of `doze` in a sandbox, with the fixture registry: part of `fixture.rs`, split for its size.
#![allow(dead_code)]

use super::{FakeHost, Sandbox, test_key};
use base64ct::Encoding as _;
use doze_cli::registry::{self, Base, signed};
use doze_cli::{Ctx, Host as _, Terminals};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What one in-process run printed and how it ended.
pub(crate) struct Ran {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `args` in-process in the sandbox with the fixture registry (or none answering when `online` is false).
pub(crate) fn run(
    sb: &Sandbox,
    host: &FakeHost,
    term: Terminals,
    online: bool,
    args: &[&str],
) -> Ran {
    run_in(sb, host, term, online, &sb.project(), args)
}

/// [`run`], in the folder `cwd`.
#[allow(dead_code)]
pub(crate) fn run_in(
    sb: &Sandbox,
    host: &FakeHost,
    term: Terminals,
    online: bool,
    cwd: &Path,
    args: &[&str],
) -> Ran {
    let mut out = Vec::new();
    let (code, stderr) = run_to(sb, host, term, online, (cwd, args), &mut out);
    Ran {
        code,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr,
    }
}

/// [`run`], printing into `printed` as it goes, so another thread can wait for what it prints
/// ([`Printed::wait_lines`]); `Ran::stdout` is all of it.
#[allow(dead_code)]
pub(crate) fn run_printing(
    sb: &Sandbox,
    host: &FakeHost,
    term: Terminals,
    online: bool,
    args: &[&str],
    printed: &Printed,
) -> Ran {
    let mut out = printed.clone();
    let (code, stderr) = run_to(sb, host, term, online, (&sb.project(), args), &mut out);
    Ran {
        code,
        stdout: printed.text(),
        stderr,
    }
}

/// What a run prints, shared with the threads that wait for it.
#[derive(Clone, Default)]
pub(crate) struct Printed(Arc<(Mutex<Vec<u8>>, Condvar)>);

impl Printed {
    /// Waits until `n` whole lines have been printed, at most `limit`; whether they were.
    #[allow(dead_code)]
    pub(crate) fn wait_lines(&self, n: usize, limit: Duration) -> bool {
        let (buf, printed) = &*self.0;
        let deadline = Instant::now() + limit;
        let mut b = buf.lock().unwrap();
        while b.iter().filter(|c| **c == b'\n').count() < n {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            b = printed.wait_timeout(b, left).unwrap().0;
        }
        true
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.0.lock().unwrap()).into_owned()
    }
}

impl Write for Printed {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let (buf, printed) = &*self.0;
        buf.lock().unwrap().extend_from_slice(bytes);
        printed.notify_all();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// No run may fall back to the person's own home or doze home, neither this one nor a daemon it starts, which takes this
/// process's environment and reads its doze home in the stack's file.
fn kept_from_the_person(sb: &Sandbox, host: &FakeHost, cwd: &Path) {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let own = doze_names::known_homes::person_home();
    let person = own.as_deref().and_then(Path::parent);
    let set = |name: &str| host.env.get(name).map(std::path::PathBuf::from);
    let homes = [
        Some(sb.home()),
        set("HOME"),
        set("DOZE_HOME"),
        host.person_home.clone(),
    ];
    for at in homes.into_iter().flatten() {
        let theirs = own.iter().map(|o| o.as_path()).chain(person);
        for real_one in theirs {
            assert!(
                real(&at) != real(real_one),
                "a test must not run in {}",
                at.display()
            );
        }
    }
    let starts = host.daemon_exe.as_deref() == Some(Path::new(env!("CARGO_BIN_EXE_doze")));
    let stack = std::fs::read_to_string(cwd.join("doze.hcl")).unwrap_or_default();
    let told = stack.lines().any(|l| l.starts_with("home"));
    assert!(
        !starts || stack.is_empty() || told || std::env::var_os("DOZE_HOME").is_some(),
        "a real daemon would use the person's own doze home: the doze.hcl needs a home"
    );
}

/// One in-process run of `args` in the folder `cwd`, printing to `out`: its exit code and what it wrote to stderr.
fn run_to(
    sb: &Sandbox,
    host: &FakeHost,
    term: Terminals,
    online: bool,
    (cwd, args): (&Path, &[&str]),
    out: &mut dyn Write,
) -> (u8, String) {
    kept_from_the_person(sb, host, cwd);
    let mut err = Vec::new();
    let bases = if online {
        vec![Base::Dir(sb.registry())]
    } else {
        vec![Base::Dir(sb.root.join("unreachable"))]
    };
    let key = signed::parse_key(&base64ct::Base64::encode_string(
        test_key().verifying_key().as_bytes(),
    ))
    .unwrap();
    let mut ctx = Ctx {
        host,
        out,
        err: &mut err,
        term,
        home: sb.home(),
        cwd: cwd.to_path_buf(),
        registry: registry::Config {
            bases,
            key,
            budget: Duration::from_secs(3),
        },
        now: host.now(),
    };
    let argv = std::iter::once("doze")
        .chain(args.iter().copied())
        .map(Into::into)
        .collect();
    // The keychain is a stand-in, empty unless the test put one in: no run asks the real one.
    let stand_in = !doze_names::trust_store::fake::active();
    if stand_in {
        doze_names::trust_store::fake::install(doze_names::trust_store::fake::Store::default());
    }
    let code = doze_cli::run(argv, &mut ctx).code();
    if stand_in {
        doze_names::trust_store::fake::take();
    }
    (code, String::from_utf8_lossy(&err).into_owned())
}

/// The same sandbox and host through the standalone front door: `dzc <args>` (`doze_containers_cli::main` with
/// `Invocation::dzc()`), as `doze containers <args>` runs through [`run`].
#[allow(dead_code)]
pub(crate) fn run_dzc(sb: &Sandbox, host: &FakeHost, term: Terminals, args: &[&str]) -> Ran {
    dzc_door(sb, host, term, args, doze_cli::dzc)
}

/// What starts a transcript's command typed to `dzc` alone (`$ dzc …`: it reaches no doze stack) rather than `doze`.
#[allow(dead_code)]
pub(crate) const DZC: &str = "dzc";

/// A transcript's command, through its door: `dzc` alone ([`run_dzc_alone`]) or `doze` ([`run`]).
#[allow(dead_code)]
pub(crate) fn run_typed(
    sb: &Sandbox,
    host: &FakeHost,
    term: Terminals,
    registry: bool,
    args: &[&str],
) -> Ran {
    match args.split_first() {
        Some((&DZC, rest)) => run_dzc_alone(sb, host, term, rest),
        _ => run(sb, host, term, registry, args),
    }
}

/// A transcript's command as it was typed: `dzc stop web`, `doze containers stop web`.
#[allow(dead_code)]
pub(crate) fn typed(c: &str) -> String {
    let line = if c.starts_with(DZC) {
        c.to_owned()
    } else {
        format!("doze {c}")
    };
    line.trim_end().to_owned()
}

/// [`run_dzc`] as the `dzc` program itself runs: it reaches no doze stack (`doze_cli::dzc_alone`).
#[allow(dead_code)]
pub(crate) fn run_dzc_alone(sb: &Sandbox, host: &FakeHost, term: Terminals, args: &[&str]) -> Ran {
    dzc_door(sb, host, term, args, doze_cli::dzc_alone)
}

fn dzc_door(
    sb: &Sandbox,
    host: &FakeHost,
    term: Terminals,
    args: &[&str],
    door: fn(Vec<std::ffi::OsString>, &mut Ctx<'_>) -> u8,
) -> Ran {
    kept_from_the_person(sb, host, &sb.project());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let key = signed::parse_key(&base64ct::Base64::encode_string(
        test_key().verifying_key().as_bytes(),
    ))
    .unwrap();
    let mut ctx = Ctx {
        host,
        out: &mut out,
        err: &mut err,
        term,
        home: sb.home(),
        cwd: sb.project(),
        registry: registry::Config {
            bases: vec![Base::Dir(sb.root.join("unreachable"))],
            key,
            budget: Duration::from_secs(3),
        },
        now: host.now(),
    };
    let argv = std::iter::once("dzc")
        .chain(args.iter().copied())
        .map(Into::into)
        .collect();
    let code = door(argv, &mut ctx);
    Ran {
        code,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    }
}

pub(super) fn run_as_root_here(script: &str) -> Result<(), doze_cli::ctx::Refused> {
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", script])
        .output();
    let out = out.map_err(|e| doze_cli::ctx::Refused::Failed(e.to_string()))?;
    let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    out.status
        .success()
        .then_some(())
        .ok_or(doze_cli::ctx::Refused::Failed(said))
}
