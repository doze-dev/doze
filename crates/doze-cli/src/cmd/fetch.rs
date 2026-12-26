//! A module's registry files for a command, by rule 5: a read command uses this machine's copy and refreshes it in
//! the background when it is a day old; only a module this machine has never seen goes out, with a progress line on a
//! terminal, and then it waits as long as `registry::PATIENCE`: there is nothing else to show. Every index is checked against the registry key, the cached copy included, and
//! a fetched one against the newest this machine has seen. That an index was refused is kept beside the copy
//! ([`refusal`]), so a command that goes on from the copy can say so.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::registry::index::{self, Index};
use crate::registry::meta::{self, Meta};
use crate::registry::served::{self, Served};
use crate::registry::source::Source;
use crate::registry::{Cache, FetchError, Wait};
use std::time::Duration;

const STALE: Duration = Duration::from_secs(86_400);

/// Where a file came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Origin {
    Fetched { from: String },
    Cached { age: Duration },
}

/// What to do when this machine has a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prefer {
    /// Use it (read commands).
    Cache,
    /// Ask the registry first; the copy is the fallback (a refresh).
    Network,
    /// The same, for a person who asked what the registry has now (`modules verify`): it is given time to answer.
    Asked,
}

/// A module's verified index and its documentation.
#[derive(Debug)]
pub(crate) struct Module {
    pub index: Index,
    pub meta: Option<Meta>,
    pub origin: Origin,
    /// Why the registry's own index was refused, when it was and this is the copy.
    pub refused: Option<Refusal>,
}

/// An index that was refused, as it is kept until a good one comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub message: String,
    pub fix: String,
}

fn refusal_file(src: &Source) -> String {
    src.file("index.refused")
}

/// Why the last index the registry served of `src` was refused, when it was.
pub(crate) fn refusal(ctx: &Ctx<'_>, src: &Source) -> Option<Refusal> {
    let (text, _) = Cache::new(&ctx.home).read(&refusal_file(src), ctx.now)?;
    let (message, fix) = text.trim_end().split_once('\n')?;
    Some(Refusal {
        message: message.into(),
        fix: fix.into(),
    })
}

/// Loads `src`'s index (and, with `docs`, its documentation).
pub(crate) fn module(
    ctx: &mut Ctx<'_>,
    src: &Source,
    docs: bool,
    prefer: Prefer,
) -> Result<Module, Diagnostic> {
    let cache = Cache::new(&ctx.home);
    if prefer == Prefer::Cache
        && let Some((m, age)) = cached(ctx, &cache, src, docs)
    {
        if age > STALE || m.refused.is_some() {
            let _ = ctx
                .host
                .spawn_background(&["__refresh", "--module", &src.to_string()]);
        }
        return Ok(m);
    }
    let held = cached(ctx, &cache, src, docs);
    let wait = if prefer == Prefer::Asked || held.is_none() {
        Wait::Long
    } else {
        Wait::Short
    };
    match fetch(ctx, &cache, src, docs, wait) {
        Ok(m) => Ok(m),
        Err(Failure::Unreachable(why)) => {
            // It had its time: what this command asks next does not wait as long again.
            ctx.registry.patience = ctx.registry.budget;
            match held {
                Some((m, _)) => Ok(m),
                None => Err(unreachable(src, &why)),
            }
        }
        Err(Failure::Refused(d)) => Err(d),
    }
}

/// Starts fetching `src`'s documentation apart from this command when this machine lacks it for `version`.
pub(crate) fn keep_docs(ctx: &Ctx<'_>, src: &Source, version: &str) {
    if !Cache::new(&ctx.home).documents(src, version) {
        let _ = ctx
            .host
            .spawn_background(&["__refresh", "--module", &src.to_string()]);
    }
}

/// This machine's verified copy of `src`'s index alone, and its age; no network.
pub(crate) fn held_index(ctx: &Ctx<'_>, src: &Source) -> Option<(Index, Duration)> {
    cached(ctx, &Cache::new(&ctx.home), src, false).map(|(m, age)| (m.index, age))
}

/// What this machine already holds of `src` (its verified index and its documentation), with no network and nothing
/// written: none when it has not got both.
pub(crate) fn held(ctx: &Ctx<'_>, src: &Source) -> Option<Module> {
    cached(ctx, &Cache::new(&ctx.home), src, true).map(|(m, _)| m)
}

enum Failure {
    Unreachable(FetchError),
    Refused(Diagnostic),
}

/// This machine's copy, if it has a whole one that still verifies.
fn cached(ctx: &Ctx<'_>, cache: &Cache, src: &Source, docs: bool) -> Option<(Module, Duration)> {
    let (text, age) = cache.read(&src.file("index.yaml"), ctx.now)?;
    let idx = index::open(text.as_bytes(), &ctx.registry.key).ok()?;
    let meta = if docs {
        Some(meta::parse(&cache.read(&src.file("meta.yaml"), ctx.now)?.0).ok()?)
    } else {
        None
    };
    Some((
        Module {
            index: idx,
            meta,
            origin: Origin::Cached { age },
            refused: refusal(ctx, src),
        },
        age,
    ))
}

fn fetch(
    ctx: &mut Ctx<'_>,
    cache: &Cache,
    src: &Source,
    docs: bool,
    wait: Wait,
) -> Result<Module, Failure> {
    let progress = ctx.term.stderr;
    if progress {
        let _ = write!(ctx.err, "fetching {} from the registry…", src.short());
        let _ = ctx.err.flush();
    }
    let got = fetch_files(ctx, cache, src, docs, wait);
    if progress {
        let _ = write!(ctx.err, "\r\x1b[K");
    }
    got
}

fn fetch_files(
    ctx: &Ctx<'_>,
    cache: &Cache,
    src: &Source,
    docs: bool,
    wait: Wait,
) -> Result<Module, Failure> {
    let got = ctx
        .registry
        .index(&ctx.home, src, wait)
        .and_then(Served::newest)
        .map_err(|f| match f {
            served::Failure::Fetch(FetchError::Missing { .. }) => {
                Failure::Refused(no_such_module(ctx, src))
            }
            served::Failure::Fetch(e) => Failure::Unreachable(e),
            f => {
                let d = bad_index(src, &f);
                if f.refused() {
                    let kept = format!("{}\n{}\n", d.message, f.fix());
                    let _ = cache.write(&refusal_file(src), kept.as_bytes());
                }
                Failure::Refused(d)
            }
        })?;
    let meta = if docs {
        let m = match ctx.registry.get_within(&src.file("meta.yaml"), wait) {
            Ok(m) => m,
            Err(FetchError::Missing { from }) => {
                let d = Diagnostic::new(
                    ids::REGISTRY_UNREADABLE,
                    format!("the registry has no documentation for {}", src.short()),
                );
                return Err(Failure::Refused(
                    d.note(format!("{from} serves its index but no meta.yaml")),
                ));
            }
            Err(e) => return Err(Failure::Unreachable(e)),
        };
        let parsed = meta::parse(&String::from_utf8_lossy(&m.body)).map_err(|e| {
            Failure::Refused(Diagnostic::new(
                ids::REGISTRY_UNREADABLE,
                format!(
                    "the registry's documentation for {} can't be read: {}",
                    src.short(),
                    e.message
                ),
            ))
        })?;
        let _ = cache.write(&src.file("meta.yaml"), &m.body);
        Some(parsed)
    } else {
        None
    };
    // Kept only once it verified, so the cache never holds an index the key did not sign.
    let _ = cache.write(&src.file("index.yaml"), &got.body);
    cache.forget(&refusal_file(src));
    Ok(Module {
        index: got.index,
        meta,
        origin: Origin::Fetched { from: got.from },
        refused: None,
    })
}

/// An index that was served and is of no use, and why.
fn bad_index(src: &Source, f: &served::Failure) -> Diagnostic {
    let (name, why) = (src.short(), f.why());
    let from = format!("from {}", f.from().unwrap_or("the registry"));
    if !f.refused() {
        return Diagnostic::new(
            ids::REGISTRY_UNREADABLE,
            format!("the registry's index for {name} can't be read: {why}"),
        )
        .note(from)
        .fix("doze bug (this is the registry's problem or doze's, not yours)");
    }
    let id = match f {
        served::Failure::Older(_) => ids::REGISTRY_OLDER,
        _ => ids::REGISTRY_UNSIGNED,
    };
    Diagnostic::new(
        id,
        format!("the registry's index for {name} is refused: {why}"),
    )
    .note(format!("{from}; nothing from it was used"))
    .fix(f.fix())
}

fn unreachable(src: &Source, why: &FetchError) -> Diagnostic {
    Diagnostic::new(
        ids::REGISTRY_UNREACHABLE,
        format!(
            "the module registry can't be reached, and this machine has no copy of {}",
            src.short()
        ),
    )
    .note(why.reasons())
    .fix("check the network and run it again · doze doctor checks the registry")
}

/// What is said of a module type that doze once had and that now runs as a container.
pub(crate) fn a_container_now(ty: &str) -> Option<Diagnostic> {
    let (what, image) = doze_config::kinds::runs_as(ty)?;
    Some(
        Diagnostic::new(
            ids::NO_SUCH_MODULE,
            format!("doze has no {ty} module: {what} runs as a container"),
        )
        .fix(format!(
            "write container {what:?} {{ image = {image:?} … }} in doze.hcl; the whole block, to copy, is at {}",
            doze_config::kinds::recipe_page(what)
        )),
    )
}

/// "No module called X", with the nearest name the registry (or this machine) knows.
fn no_such_module(ctx: &Ctx<'_>, src: &Source) -> Diagnostic {
    let mut known = Cache::new(&ctx.home).modules(src.ns());
    if let Ok(cat) = ctx.registry.get("index.json")
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&cat.body)
        && let Some(mods) = v
            .pointer(&format!("/namespaces/{}/modules", src.ns()))
            .and_then(|m| m.as_object())
    {
        known.extend(mods.keys().cloned());
    }
    let d = Diagnostic::new(
        ids::NO_SUCH_MODULE,
        format!("there is no module called {} in the registry", src.short()),
    );
    match crate::suggest::nearest(src.name(), &known) {
        Some(near) => d.fix(format!("did you mean {near}? doze modules docs {near}")),
        None => d.fix(format!(
            "the registry lists every module: {}/",
            crate::registry::WEB
        )),
    }
}
