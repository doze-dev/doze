//! In-process runs of `doze` in a sandbox, with the fixture registry: part of `fixture.rs`, split for its size.
#![allow(dead_code)]

use super::{FakeHost, Sandbox, test_key};
use base64ct::Encoding as _;
use doze_cli::registry::{self, Base, signed};
use doze_cli::{Ctx, Host as _, Terminals};
use std::path::Path;
use std::time::Duration;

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
    let (mut out, mut err) = (Vec::new(), Vec::new());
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
        out: &mut out,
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
    Ran {
        code,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    }
}

/// The same sandbox and host through the standalone front door: `dzc <args>` (`doze_containers_cli::main` with
/// `Invocation::dzc()`), as `doze containers <args>` runs through [`run`].
#[allow(dead_code)]
pub(crate) fn run_dzc(sb: &Sandbox, host: &FakeHost, term: Terminals, args: &[&str]) -> Ran {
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
    let code = doze_cli::dzc(argv, &mut ctx);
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
