//! The steps around a command's run (Go's `runtime/steps.go`, lifecycle.md): `setup` once per data folder, `on_ready`
//! once it is ready, `stop` in place of the signals. Each is argument words (from doze.hcl `sh -c` and the line); its output goes to
//! the instance's log under a step tag, and each is a journal event with how long it took.

use crate::cut_short::CutShort;
use crate::logs::RunLog;
use crate::pidfile::Pids;
use crate::process::Step;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The file in the data folder that says setup ran, holding a hash of the steps it ran (Go's on-disk format).
pub const SETUP_MARKER: &str = ".doze-setup";

/// How long a command gets to exit after its `stop` steps ran, before the signals.
pub const STOP_PATIENCE: Duration = Duration::from_secs(10);

/// The moment a step runs at: `setup`, `on_ready`, `stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Setup,
    OnReady,
    Stop,
}

impl Moment {
    pub fn as_str(self) -> &'static str {
        match self {
            Moment::Setup => "setup",
            Moment::OnReady => "on_ready",
            Moment::Stop => "stop",
        }
    }
}

/// Where and with what steps run: the command's own folder and environment.
#[derive(Debug, Clone)]
pub struct StepEnv {
    pub dir: PathBuf,
    pub env: BTreeMap<String, String>,
    /// Where a step is recorded while it runs (so a daemon killed meanwhile leaves nothing the next one cannot find).
    pub pids: Option<Pids>,
    /// Where a step is left whose start is given up.
    pub cut: Option<Arc<CutShort>>,
}

/// One step that ran: what the journal records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub took: Duration,
    /// `setup: <line>`, with ` — <error>` when it failed.
    pub detail: String,
}

fn setup_hash(steps: &[Step]) -> String {
    let lines: Vec<&str> = steps.iter().map(|s| s.line.as_str()).collect();
    hex::encode(Sha256::digest(lines.join("\n").as_bytes()))
}

/// Whether setup has to run for this data folder: there are steps, and the marker is missing or names other steps.
pub fn setup_needed(data_dir: &Path, steps: &[Step]) -> bool {
    if steps.is_empty() {
        return false;
    }
    let have = std::fs::read_to_string(data_dir.join(SETUP_MARKER)).unwrap_or_default();
    have.trim() != setup_hash(steps)
}

/// Records that setup ran for these steps.
pub fn mark_setup_done(data_dir: &Path, steps: &[Step]) -> std::io::Result<()> {
    std::fs::write(
        data_dir.join(SETUP_MARKER),
        format!("{}\n", setup_hash(steps)),
    )
}

/// Runs `steps` one after another, stopping at the first failure. `ran` hears about each.
pub(crate) async fn run(
    (e, name): (&crate::Engine, &str),
    (moment, steps): (Moment, &[Step]),
    at: &StepEnv,
    log: &RunLog,
    mut ran: impl FnMut(Ran),
) -> Result<(), String> {
    for step in steps {
        if step.line.trim().is_empty() {
            continue;
        }
        let started = Instant::now();
        // One that stops it has its own time, which the stop says.
        let doing = (moment != Moment::Stop)
            .then(|| e.at(name, format!("running {}: {}", moment.as_str(), step.line)));
        let cut = at.cut.as_deref().filter(|_| moment != Moment::Stop);
        if let Some(cut) = cut {
            cut.begins();
            // Asked once the step counts as running: whoever stops it from here on waits for it, and whoever did before is
            // seen here. The start is dropped at this await, so no step begins on what is being stopped.
            if e.update(|c| c.m.start_given_up(name)) {
                std::future::pending::<()>().await;
            }
        }
        let res = run_one(moment, step, at, log).await;
        if let Some(cut) = cut {
            cut.ended();
        }
        drop(doing);
        let mut detail = format!("{}: {}", moment.as_str(), step.line);
        if let Err(e) = &res {
            detail.push_str(" — ");
            detail.push_str(e);
        }
        ran(Ran {
            took: started.elapsed(),
            detail,
        });
        if let Err(e) = res {
            return Err(format!(
                "{} step \"{}\" failed: {e}",
                moment.as_str(),
                step.line
            ));
        }
    }
    Ok(())
}

/// The longest one `setup` or `on_ready` step may run (a `bun install` included); a `stop` step gets [`STOP_PATIENCE`].
pub const STEP_LIMIT: Duration = Duration::from_secs(600);

async fn run_one(moment: Moment, step: &Step, at: &StepEnv, log: &RunLog) -> Result<(), String> {
    let limit = match moment {
        Moment::Stop => STOP_PATIENCE,
        Moment::Setup | Moment::OnReady => STEP_LIMIT,
    };
    let stream = format!("{}{}", doze_logstore::STEP_PREFIX, moment.as_str());
    let short = crate::short::Short {
        argv: &step.argv,
        env: Some(&at.env),
        dir: Some(&at.dir),
        out: Some((log, &stream)),
        capture: None,
        cut: match moment {
            Moment::Setup | Moment::OnReady => at.cut.as_deref(),
            Moment::Stop => None,
        },
    };
    crate::short::run(short, limit, at.pids.as_ref()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_holds_gos_hash_of_the_lines() {
        let d = std::env::temp_dir().join(format!("doze-engine-steps-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let steps = vec![Step::argv(["bun", "install"]), Step::argv(["make", "db"])];
        assert!(setup_needed(&d, &steps));
        assert!(!setup_needed(&d, &[]));
        mark_setup_done(&d, &steps).unwrap();
        assert!(!setup_needed(&d, &steps));
        // Go: sha256 of the lines joined by "\n", hex, then a newline.
        let want = hex::encode(Sha256::digest(b"bun install\nmake db"));
        assert_eq!(
            std::fs::read_to_string(d.join(SETUP_MARKER)).unwrap(),
            format!("{want}\n")
        );
        assert!(setup_needed(&d, &steps[..1]), "other steps run again");
        let _ = std::fs::remove_dir_all(&d);
    }
}
