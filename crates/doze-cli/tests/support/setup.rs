//! The `@` lines of a transcript: the sandbox a scenario runs in (a project, this machine's copies, the update
//! state, the environment).

use super::fixture::{self, FakeHost, Sandbox};
use doze_control::fixture::{FixtureDaemon, Script};
use doze_projects::StackKey;
use std::path::Path;

/// Builds the scenario's sandbox and host.
pub(crate) fn prepare(setup: &[String]) -> (Sandbox, FakeHost, Option<FixtureDaemon>) {
    let sb = Sandbox::new("t");
    fixture::write_registry(&sb.registry());
    // The machine's files under the sandbox, and the zone off: what the machine's setup checks differs by system, so
    // transcripts (one text for every system) leave it out; tests/privileged.rs covers it, system by system.
    let mut host = host_for(&sb);
    // The times it prints are the same wherever it runs; `@ env TZ=` says another zone.
    host.env.insert("TZ".into(), "UTC".into());
    let mut daemon = None;
    for d in setup {
        let (verb, arg) = d.split_once(' ').unwrap_or((d, ""));
        match verb {
            "registry" | "tty" | "no-json" | "untimed" | "unix" => {}
            "privileged-runs" | "engine" | "link" => containers(&sb, &mut host, verb, arg),
            // `@ types volumes`: what the person types at the next question that wants a word.
            "types" => host.answers.borrow_mut().push_back(arg.to_owned()),
            "env" => {
                let (k, v) = arg.split_once('=').unwrap();
                let v = v.replace("{sandbox}", &sb.root.display().to_string());
                host.env.insert(k.into(), v);
            }
            "browser-fails" => host.browser_fails = true,
            // `@ app`: a Doze.app in an Applications folder of the sandbox, which the host reports.
            "app" => host.apps.push(install_app(&sb)),
            "now" => host.now = Some(stamp(arg)),
            "version" => host.version = Some(arg.to_owned()),
            "daemon" => {
                let key = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
                daemon = Some(start_daemon(&sb, &key, arg));
            }
            // `@ shared shared-owner`: doze's own daemon for the containers that projects share.
            // The daemon's note that it read doze.hcl as it is.
            "started" => started(&sb),
            "shared" => {
                let key = doze_projects::shared::key(&sb.home());
                let owner = start_daemon(&sb, &key, arg);
                // It runs, so this program is never started for it.
                host.daemon_exe = Some(sb.root.join("no-such-doze"));
                host.keep.borrow_mut().push(Box::new(owner));
            }
            // `@ logfile api r000001.s000.log <line>`: a line in the stack's log store.
            "logfile" => {
                let mut parts = arg.splitn(3, ' ');
                let (inst, seg, text) = (
                    parts.next().unwrap(),
                    parts.next().unwrap(),
                    parts.next().unwrap(),
                );
                append(&state_dir(&sb).join("logs").join(inst).join(seg), text);
            }
            // `@ journal <json>`: an event in the stack's journal; `{project}` is the project's folder.
            "journal" => journal(&sb, arg),
            "file" => {
                let (path, text) = arg.split_once(' ').unwrap();
                let to = sb.root.join(path);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::write(to, text.replace("\\n", "\n")).unwrap();
            }
            "project" => project(&sb, arg),
            // `@ exe bin/psql`: an empty program under the sandbox, runnable (a client `connect` finds).
            "exe" => exe(&sb.root.join(arg)),
            "cached" => {
                for f in ["index.yaml", "meta.yaml"] {
                    let to = sb.home().join("registry/doze").join(arg).join(f);
                    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                    std::fs::copy(sb.registry().join("doze").join(arg).join(f), to).unwrap();
                }
            }
            "index" => index(&sb, arg),
            "copy" | "copy-bad" => module_copy(&sb, arg, verb == "copy"),
            "latest" => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs();
                let state = serde_json::json!({"checked_at": now, "latest": {"version": arg, "news": ["viewdb sleeps with a snapshot"], "security": false}});
                std::fs::write(sb.home().join("update.json"), state.to_string()).unwrap();
            }
            other => panic!("unknown setup line `@ {other}`"),
        }
    }
    (sb, host, daemon)
}

/// `@ index changed viewdb`: what the registry serves as a module's index, not as it was sealed; or `older` than one
/// this machine has seen.
fn index(sb: &Sandbox, arg: &str) {
    let (how, m) = arg.split_once(' ').unwrap();
    let file = sb.registry().join(format!("doze/{m}/index.yaml"));
    let served = std::fs::read_to_string(&file).unwrap();
    let now = match how {
        "changed" => served.replace("\"doze\":\"0.3.0\"", "\"doze\":\"9.9.9\""),
        "unsealed" => served.split_once("seal: ").unwrap().0.to_owned(),
        "older" => {
            let at = doze_cli::registry::Base::Dir(sb.registry()).address();
            let seen = doze_cli::registry::seen::Seen::new(&sb.home());
            assert_eq!(
                seen.newer(&at, &format!("doze/{m}"), 20_261_226_000_005),
                None
            );
            return;
        }
        other => panic!("unknown `@ index {other}`"),
    };
    assert_ne!(now, served);
    std::fs::write(file, now).unwrap();
}

/// This machine's copy of a module, `viewdb 0.2.1`; one that is not `good` has another archive's sum.
fn module_copy(sb: &Sandbox, arg: &str, good: bool) {
    let (m, v) = arg.split_once(' ').unwrap();
    let t = doze_cli::platform::triple();
    let dir = sb.home().join(format!("modules/doze/{m}/{v}-{t}"));
    std::fs::create_dir_all(&dir).unwrap();
    let sha = if good {
        fixture::archive_sha(m, v)
    } else {
        "1".repeat(64)
    };
    std::fs::write(dir.join(".doze-archive-sha"), format!("sha256:{sha}\n")).unwrap();
}

/// An empty program at `to`, runnable.
fn exe(to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(to, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A fixture daemon playing `tests/fixtures/daemon/<name>.ndjson` on the control socket of the stack `key`;
/// `{sandbox}` in it is the sandbox's folder.
fn start_daemon(sb: &Sandbox, key: &StackKey, name: &str) -> FixtureDaemon {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/daemon/{name}.ndjson"));
    let text = std::fs::read_to_string(&script)
        .unwrap()
        .replace("{sandbox}", &sb.root.display().to_string());
    let mut script = Script::parse(name, &text).unwrap();
    // The daemon runs this doze unless the script says another (`{"build":…}`): the "older doze" line is the exception.
    script.build.get_or_insert_with(doze_cli::ctx::build);
    let sock = key.socket();
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    FixtureDaemon::start(&sock, script).unwrap()
}

/// Whether this machine has the daemon's local control socket (Windows has none yet: doze-os `local`). The tests
/// that need a running daemon are skipped where it has none, as doze-control's own are.
pub(crate) fn sockets() -> bool {
    static ONCE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONCE.get_or_init(probe)
}

fn probe() -> bool {
    let p = std::env::temp_dir().join(format!("dz-probe-{}.sock", std::process::id()));
    match doze_os::local::LocalListener::bind(&p) {
        Ok(_) => {
            let _ = std::fs::remove_file(&p);
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
            eprintln!("skipped: {e}");
            false
        }
        Err(e) => panic!("{e}"),
    }
}

/// The sandbox project's state folder under the doze home.
fn state_dir(sb: &Sandbox) -> std::path::PathBuf {
    StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"))
        .dir()
        .to_path_buf()
}

fn journal(sb: &Sandbox, line: &str) {
    let line = line.replace("{project}", &sb.project().display().to_string());
    append(&state_dir(sb).join("run/journal.jsonl"), &line);
}

fn append(path: &Path, line: &str) {
    use std::io::Write;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(f, "{line}").unwrap();
}

fn stamp(s: &str) -> std::time::SystemTime {
    doze_control::Timestamp::parse(s)
        .and_then(|t| t.to_system_time())
        .unwrap()
}

/// A Doze.app (an empty program) in the sandbox's Applications folder; that folder.
fn install_app(sb: &Sandbox) -> std::path::PathBuf {
    let apps = sb.root.join("Applications");
    let exe = apps
        .join("Doze.app")
        .join("Contents")
        .join("MacOS")
        .join("doze-app");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "").unwrap();
    apps
}

fn project(sb: &Sandbox, kind: &str) {
    let p = sb.project();
    let hcl = if kind == "shop" {
        SHOP
    } else {
        "module viewdb \"cache\" { version = 9 }\nmodule recorddb \"db\" { version = 17 }\n"
    };
    std::fs::write(p.join("doze.hcl"), hcl).unwrap();
    let lock = match kind {
        "pinned" => fixture::lock_text(false),
        "tampered" => fixture::lock_text(true),
        "conflict" => "doze: 0.2.1\nmodules:\n<<<<<<< HEAD\n    doze/viewdb:\n        version: 0.2.1\n=======\n    doze/viewdb:\n        version: 0.3.0\n>>>>>>> main\n".into(),
        "bare" | "shop" => return,
        other => panic!("unknown project `{other}`"),
    };
    std::fs::write(p.join("doze.lock"), lock).unwrap();
}

/// The stack of Go's status goldens (cmd/doze/golden_test.go `shopConfig`), as written there but for
/// the two database modules, which have made-up names.
/// As `DOZE_ZONE=off` has it, for the bare projects, which have no domains.
struct NamesOff;

impl doze_config::host::DomainChecks for NamesOff {
    fn valid_domain(&self, _: &str) -> Result<(), String> {
        unreachable!("no domain")
    }
    fn route_domain(&self, _: &str) -> String {
        unreachable!("no domain")
    }
    fn check_certificate(&self, _: &Path, _: &Path, _: &str) -> Result<(), String> {
        unreachable!("no domain")
    }
    fn unnamed(&self, _: &Path, _: Option<&str>) -> Option<doze_config::model::Unnamed> {
        Some(doze_config::model::Unnamed::SwitchedOff)
    }
}

fn started(sb: &Sandbox) {
    let run = recorded(sb);
    std::fs::remove_file(run.blocks_file()).unwrap();
}

/// What a daemon notes that started with the project's doze.hcl as it is now.
pub(crate) fn recorded(sb: &Sandbox) -> doze_daemon::ctl::RunDir {
    let config = sb.project().join("doze.hcl");
    let key = StackKey::for_config(&sb.home(), &config);
    let run = doze_daemon::ctl::RunDir::of(key.dir());
    std::fs::create_dir_all(run.path()).unwrap();
    let opts = doze_config::Options {
        host: &doze_config::host::OsHost { domains: &NamesOff },
        modules: &doze_config::NoModules,
        vars: Default::default(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    let cfg = doze_config::load_shape(&config.to_string_lossy(), &opts);
    doze_daemon::ctl::write_record(&run, &cfg.unwrap()).unwrap();
    // The other prints have the home of whoever runs the tests in them.
    std::fs::remove_file(run.path().join("settings.prints")).unwrap();
    run
}

const SHOP: &str = r#"
stack = "shop"

module recorddb "db" {
  version = 16
  port    = 5432
}

module viewdb "cache" {
  version = 9
  port    = 6379
}

module kafka "events" {
  version = 4
  port    = 9092
}

app "api" {
  run  = "go run ./cmd/api"
  port = 8080
  env  = { DATABASE_URL = module.db.url }
}

app "worker" {
  run = "go run ./cmd/worker"
  env = { KAFKA = module.events.address }
}

app "web" {
  run  = "go run ./cmd/web"
  port = 8090
}
"#;

/// The machine's files under the sandbox, and the zone off: what the machine's setup checks differs by system, so
/// transcripts (one text for every system) leave it out; tests/privileged.rs covers it, system by system. The
/// containers engine is looked for under the sandbox too (a scripted one with `@ engine`), never the machine's.
fn host_for(sb: &Sandbox) -> FakeHost {
    let mut host = FakeHost {
        system: Some(sb.root.join("system")),
        ..FakeHost::default()
    };
    host.env.insert("DOZE_ZONE".into(), "off".into());
    host.env.insert(
        "DOZE_CONTAINERS_RUN".into(),
        sb.root.join("run").display().to_string(),
    );
    host
}

/// The containers engine's lines: `@ engine awake` (a scripted engine, tests/fixtures/engine/awake.ndjson, at
/// {sandbox}/run), `@ link system/var/run/docker.sock /Users/me/.docker/run/docker.sock` (a symbolic link in the
/// sandbox), `@ privileged-runs` (root's scripts run on the sandbox's files).
#[cfg(unix)]
fn containers(sb: &Sandbox, host: &mut FakeHost, verb: &str, arg: &str) {
    match verb {
        "privileged-runs" => host.run_scripts = true,
        "engine" => host.keep.borrow_mut().push(Box::new(
            doze_containers_client::fake::FakeEngine::from_file(
                &sb.root.join("run"),
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("tests/fixtures/engine/{arg}.ndjson")),
            )
            .unwrap(),
        )),
        _ => {
            let (path, target) = arg.split_once(' ').unwrap();
            let at = sb.root.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(
                target.replace("{sandbox}", &sb.root.display().to_string()),
                at,
            )
            .unwrap();
        }
    }
}

#[cfg(not(unix))]
fn containers(_sb: &Sandbox, _host: &mut FakeHost, _verb: &str, _arg: &str) {}
