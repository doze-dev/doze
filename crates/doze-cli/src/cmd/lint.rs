//! `doze lint`: checks doze.hcl without touching the daemon, the network, doze.lock or any data.
//!
//! The first pass needs nothing but the files (doze-config's shape pass): block kinds and names, the arguments of app,
//! service and task blocks, variables, references, the dependency graph. The second reads what this machine already
//! holds about each module: its documentation (arguments and blocks it does not take, values of the wrong type,
//! required ones left out, the port it takes by default) and doze.lock's pin or the signed index (the versions it
//! serves). So two blocks on one port and a version no module serves are caught too. A module type with no usable
//! documentation here is listed as not checked and lint still exits 0; it never fetches anything itself.
//!
//! `--modules` is the deeper check: it runs the modules (through the stack's daemon when it is up, else once in
//! `doze __daemon --lint`), so it may download and pin them in doze.lock, and it also catches what only a running module
//! knows (its own judgement of a block, the extra ports it opens). A module type it cannot get a build for is listed as
//! not checked, so that run exits 11 (partial), never a tick for work not done.
//!
//! `--to-start` asks whether a new daemon would start this file ([`whole::starts`]): the plain check, which also refuses
//! what the daemon refuses of a file that loads. `doze update` puts it to the new doze, the app before it restarts a
//! stack.
//!
//! The JSON result is Go's (`config`, `declared` by kind, `disabled`, `unchecked`, `why`, `warnings`).

use crate::cli::setup::Lint;
use crate::cmd::shares;
use crate::config::{self, whole};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::view::View;
use doze_config::{Config, Kind};
use serde::Serialize;
use std::collections::BTreeMap;

/// Go's lint result; the field names are a published contract.
#[derive(Debug, Serialize)]
pub struct Verdict {
    config: String,
    declared: BTreeMap<&'static str, usize>,
    disabled: usize,
    unchecked: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    why: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
    /// What would cache the documentation of the types not checked (additive).
    #[serde(skip_serializing_if = "String::is_empty")]
    fix: String,
    /// Each module type not checked and why (additive to Go's `unchecked` and `why`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reasons: Vec<doze_control::UncheckedView>,
    /// What `unchecked` lists, for the human line: module blocks, or certificates.
    #[serde(skip)]
    what: &'static str,
}

/// What the config was loaded with doubts of, and what was changed too late to matter.
fn warnings(cfg: &doze_config::Config, a: &Lint) -> Vec<String> {
    let mut all = [cfg.warnings.clone(), crate::cmd::first_start::warnings(cfg)].concat();
    all.extend(crate::cmd::no_volume::warning(cfg));
    // A program that asks whether it starts is not kept waiting for a walk through the folders.
    if !a.to_start {
        all.extend(doze_config::lint_left_alone::warnings(cfg));
        all.extend(doze_config::lint_globs::warnings(cfg));
    }
    all
}

/// `doze lint [--modules]`.
pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Lint) -> Outcome {
    let loaded = config::shape(ctx, mode)?;
    let types = whole::module_types(&loaded.config);
    let checked = if a.modules && !types.is_empty() {
        with_modules(ctx, mode, &loaded, types)?
    } else {
        offline(ctx, mode, &loaded.project, a)?
    };
    let cfg = checked.config;
    // As typed, relative to here (`-c .` is `.`, as Go prints it).
    let shown = crate::project::shown(
        loaded
            .project
            .source
            .as_ref()
            .unwrap_or(&loaded.project.config),
        &ctx.cwd,
    );
    let problem = (a.modules && !checked.unchecked.is_empty()).then(partial);
    let verdict = Verdict {
        config: shown,
        declared: declared(&cfg),
        disabled: cfg.instances.iter().filter(|i| !i.enabled).count(),
        unchecked: checked.unchecked,
        why: checked.why,
        warnings: warnings(&cfg, a),
        fix: checked.fix,
        reasons: checked.reasons,
        what: checked.what,
    };
    Ok(Done {
        view: View::Lint(verdict),
        problem,
    })
}

/// The file as one of the passes read it, and what that pass could not check.
struct Checked {
    config: Config,
    unchecked: Vec<String>,
    why: String,
    fix: String,
    reasons: Vec<doze_control::UncheckedView>,
    what: &'static str,
}

/// The pass that needs only the files and what this machine holds; `--to-start` refuses besides what the daemon refuses
/// of a file that loads.
fn offline(
    ctx: &Ctx<'_>,
    mode: &Mode,
    project: &crate::project::Project,
    a: &Lint,
) -> Result<Checked, Diagnostic> {
    let loader = config::Loader::new(ctx, mode);
    let read = if a.to_start {
        let whole = whole::starts(ctx, &loader, project)?;
        let stack = crate::stack::Stack::find(ctx, mode)?;
        let leaves = crate::cmd::moving::given(false, a.data_agreed_as.as_deref())?;
        crate::cmd::moving::refuse(&stack, &whole.config, leaves.as_ref())?;
        let given = shares::given(a.change_shared, a.change_shared_as.as_deref())?;
        shares::judge(ctx, &whole.config, given.as_ref(), shares::UNTOUCHED)?;
        whole
    } else {
        whole::read(ctx, &loader, project)?
    };
    if read.certs_skipped {
        return Ok(Checked {
            config: read.config,
            unchecked: vec!["certificates".to_owned()],
            why: "this doze reads a certificate when it serves it".to_owned(),
            fix: String::new(),
            reasons: Vec::new(),
            what: "certificates",
        });
    }
    let unchecked: Vec<String> = read.unchecked.iter().map(|u| u.ty.clone()).collect();
    Ok(Checked {
        config: read.config,
        why: why_of(&read.unchecked),
        fix: docs_command(&unchecked),
        unchecked,
        reasons: read.unchecked,
        what: "module blocks",
    })
}

/// The deeper pass: each module's own check of its block, and the full load's warnings.
fn with_modules(
    ctx: &Ctx<'_>,
    mode: &Mode,
    loaded: &config::Loaded,
    types: Vec<String>,
) -> Result<Checked, Diagnostic> {
    let mut out = Checked {
        config: loaded.config.clone(),
        unchecked: types,
        why: String::new(),
        fix: String::new(),
        reasons: Vec::new(),
        what: "module blocks",
    };
    match module_pass(ctx, mode, &loaded.project) {
        Ok(r) if !r.ok => return Err(failed(&r.error)),
        Ok(r) => {
            out.config.warnings = r.lines;
            out.unchecked = r.unchecked.iter().map(|u| u.ty.clone()).collect();
            out.why = why_of(&r.unchecked);
            out.reasons = r.unchecked;
        }
        Err(could_not) => out.why = could_not,
    }
    Ok(out)
}

/// `--modules` could not get a build for every module type: exit 11.
fn partial() -> Diagnostic {
    Diagnostic::new(
        ids::NOT_ALL_CHECKED,
        "lint is partial: not every block was checked",
    )
    .fix("a plain doze lint checks from the documentation on this machine and accepts what it cannot (exit 0)")
}

/// One reason said once; different reasons each with its type.
fn why_of(reasons: &[doze_control::UncheckedView]) -> String {
    match reasons {
        [] => String::new(),
        [first, rest @ ..] if rest.iter().all(|u| u.why == first.why) => first.why.clone(),
        _ => "the reasons differ; they follow".to_owned(),
    }
}

/// The command that keeps the documentation of `types` on this machine.
fn docs_command(types: &[String]) -> String {
    match types {
        [] => String::new(),
        [one] => format!("doze modules docs {one} keeps it"),
        _ => "doze modules docs <module> keeps each".to_owned(),
    }
}

/// The module pass's answer: from the stack's daemon when it runs (a Go daemon has no `lint` op), else from a one-shot
/// `doze __daemon --lint`. `Err` says why it could not run at all (then every module block is unchecked).
fn module_pass(
    ctx: &Ctx<'_>,
    mode: &Mode,
    project: &crate::project::Project,
) -> Result<doze_control::Response, String> {
    use doze_control::{Error, Op, Request};
    // The daemon checks with the `--var`s it was started with; this command's own (Go's lint read them) go to the
    // one-shot instead.
    if mode.vars.is_empty()
        && let Ok(stack) = crate::stack::Stack::find(ctx, mode)
        && let Ok(Some(conn)) = stack.open(mode.timeout)
    {
        match conn.call(Request::op(Op::Lint)) {
            Ok(r) => return Ok(r),
            Err(Error::Daemon { message, .. })
                if !message.starts_with("unknown op") && !message.starts_with("this daemon") =>
            {
                return Ok(doze_control::Response {
                    ok: false,
                    error: message,
                    ..doze_control::Response::default()
                });
            }
            // A Go daemon, one that cannot lint, or one that did not answer: the check runs on its own.
            Err(_) => {}
        }
    }
    let exe = ctx
        .host
        .daemon_exe()
        .ok_or("this doze could not find its own program to run the modules with")?;
    let config = ctx
        .cwd
        .join(project.source.as_ref().unwrap_or(&project.config));
    let out = std::process::Command::new(&exe)
        .args([
            doze_daemon::ctl::ARG,
            doze_daemon::entry::LINT_ARG,
            "--config",
        ])
        .arg(&config)
        .current_dir(&ctx.cwd)
        // As `up` hands them to the daemon (`ctl::start`): never on a command line, where `ps` shows them.
        .envs(mode.vars.iter().map(|(k, v)| (format!("DOZE_VAR_{k}"), v)))
        .stdin(std::process::Stdio::null())
        // A person watching sees what takes long (its `__fetch` children say each download); a script gets the answer.
        .stderr(if mode.json || mode.quiet {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::inherit()
        })
        .output()
        .map_err(|e| format!("the module pass could not be run ({e})"))?;
    // The answer is the last line; anything printed before it is not the answer.
    let text = String::from_utf8_lossy(&out.stdout);
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    serde_json::from_slice(last.as_bytes()).map_err(|_| {
        let said = String::from_utf8_lossy(&out.stderr);
        let last = said.lines().last().unwrap_or("it said nothing");
        format!("the module pass did not answer ({last})")
    })
}

/// A module pass that found a mistake: exit 5, the load's own words (positions and all) as its lines.
fn failed(error: &str) -> Diagnostic {
    let mut lines = error.lines().filter(|l| !l.trim().is_empty());
    let first = lines
        .next()
        .unwrap_or("doze.hcl does not load with its modules");
    let mut d = Diagnostic::new(ids::CONFIG_INVALID, first.trim().to_owned());
    for l in lines {
        d = d.note(l.trim_end().to_owned());
    }
    d.fix("correct doze.hcl, then doze lint again")
}

/// How many blocks of each kind (Go counts services and tasks from their own lists).
fn declared(cfg: &Config) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    for i in &cfg.instances {
        *out.entry(i.kind().as_str()).or_insert(0) += 1;
    }
    for (kind, n) in [
        (Kind::Service, cfg.services.len()),
        (Kind::Task, cfg.tasks.len()),
    ] {
        out.insert(kind.as_str(), n);
    }
    // Go always reports services and tasks, 0 included; the human line leaves zeros out.
    out
}

impl Verdict {
    /// Go's lines: the verdict, what was not checked and why, then each warning.
    pub(crate) fn human(&self, p: Paint) -> String {
        let mut parts: Vec<String> = Vec::new();
        for kind in Kind::ALL {
            if let Some(n) = self.declared.get(kind.as_str()).filter(|n| **n > 0) {
                parts.push(plural(*n, kind.as_str()));
            }
        }
        let mut summary = if parts.is_empty() {
            "nothing declared".to_owned()
        } else {
            parts.join(", ")
        };
        if self.disabled > 0 {
            summary.push_str(&format!(" ({} disabled)", self.disabled));
        }
        let out = if self.unchecked.is_empty() {
            format!("{} {} is valid: {summary}\n", p.ok("✓"), self.config)
        } else {
            // Rule 3: no tick for a check that did not run.
            format!(
                "{} {} passes the first pass: {summary}\n  {} {} not checked ({}): {}\n",
                p.ok("✓"),
                self.config,
                p.warn("!"),
                self.what,
                self.why,
                self.unchecked.join(", ")
            )
        };
        let mut out = out;
        if !self.fix.is_empty() {
            out.truncate(out.trim_end().len());
            out.push_str(&format!(" · {}\n", self.fix));
        }
        // Reasons that differ are said per type.
        if self.reasons.iter().any(|r| r.why != self.why) {
            for r in &self.reasons {
                out.push_str(&format!("    {}: {}\n", r.ty, p.dim(&r.why)));
            }
        }
        for w in &self.warnings {
            out.push_str(&format!("  {} {w}\n", p.warn("!")));
        }
        out
    }
}

fn plural(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(reasons: &[(&str, &str)], why: &str) -> Verdict {
        Verdict {
            config: "doze.hcl".into(),
            declared: BTreeMap::from([("module", 2)]),
            disabled: 0,
            unchecked: reasons.iter().map(|(t, _)| (*t).to_owned()).collect(),
            why: why.into(),
            warnings: Vec::new(),
            fix: String::new(),
            reasons: reasons
                .iter()
                .map(|(t, w)| doze_control::UncheckedView {
                    ty: (*t).into(),
                    why: (*w).into(),
                })
                .collect(),
            what: "module blocks",
        }
    }

    /// The daemon's reasons: one said once when they agree, each with its type when they differ; the JSON keeps Go's
    /// `unchecked` (the types) and `why`, and adds `reasons`.
    #[test]
    fn each_unchecked_type_is_said_with_its_reason() {
        let p = Paint::new(false);
        let same = verdict(
            &[("recorddb", "no answer"), ("viewdb", "no answer")],
            "no answer",
        );
        assert_eq!(
            same.human(p),
            "✓ doze.hcl passes the first pass: 2 modules\n  ! module blocks not checked (no answer): recorddb, viewdb\n"
        );
        let differ = verdict(
            &[
                ("recorddb", "no answer within 3s"),
                ("viewdb", "signature check failed"),
            ],
            "each type's build could not be had; the reasons follow",
        );
        assert_eq!(
            differ.human(p),
            "✓ doze.hcl passes the first pass: 2 modules\n  ! module blocks not checked (each type's build could not be had; the reasons follow): recorddb, viewdb\n    recorddb: no answer within 3s\n    viewdb: signature check failed\n"
        );
        let json = serde_json::to_value(&differ).unwrap_or_default();
        assert_eq!(json["unchecked"], serde_json::json!(["recorddb", "viewdb"]));
        assert_eq!(json["reasons"][1]["type"], "viewdb");
    }
}
