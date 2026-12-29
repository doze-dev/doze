//! What the tests run doze in: a sandbox (a temporary doze home, a project directory, a registry on disk), never
//! `~/.doze` and never the network; a registry signed with the throwaway key of the registry's conformance fixture;
//! and a host that records what doze asked it to start instead of starting it. Each test file uses part of it.
#![allow(dead_code)]

use base64ct::Encoding as _;
use doze_cli::Host;
use doze_cli::registry::index::{Artifact, Index, Release};
use doze_cli::registry::latest::{self, Latest};
use doze_cli::registry::{seal, signed};
use ed25519_dalek::{Signer, SigningKey};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

/// The conformance fixture's private key (PKCS#8 DER, base64): its last 32 bytes are the seed. A throwaway that has
/// never signed a release (doze-registry scripts/testdata/conformance/fixture.json says so).
const TEST_KEY_PKCS8: &str = "MC4CAQAwBQYDK2VwBCIEILMabEeImicKD0vMfy+ULv2puMlyeXVu8IsuG1BrWEdc";

/// Every target CI builds on, so the fixture has an artifact for whichever runs the test.
pub(crate) const TRIPLES: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
    "aarch64-pc-windows-msvc",
    "x86_64-pc-windows-msvc",
];

pub(crate) fn test_key() -> SigningKey {
    use base64ct::{Base64, Encoding};
    let der = Base64::decode_vec(TEST_KEY_PKCS8).unwrap();
    let seed: [u8; 32] = der[der.len() - 32..].try_into().unwrap();
    SigningKey::from_bytes(&seed)
}

pub(crate) fn sign_hex(key: &SigningKey, hex: &str) -> String {
    use base64ct::{Base64, Encoding};
    Base64::encode_string(&key.sign(hex.as_bytes()).to_bytes())
}

/// The sha256 the fixture says a module's archive has: the same for every platform, so a transcript reads the same
/// on each.
pub(crate) fn archive_sha(module: &str, version: &str) -> String {
    signed::sha256_hex(format!("{module}-{version}").as_bytes())
}

/// A temporary directory tree, removed when dropped.
pub(crate) struct Sandbox {
    pub root: PathBuf,
}

impl Sandbox {
    pub(crate) fn new(tag: &str) -> Sandbox {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        // A short root: a project's control socket lies deep under it, and a Unix socket path has about 100 bytes.
        let base = Path::new("/tmp");
        let base = if base.is_dir() {
            base.to_path_buf()
        } else {
            std::env::temp_dir()
        };
        let root = base.join(format!("dz-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home", "project", "registry"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        // A daemon of the shared containers that starts in this home stays off the machine's own names service. Only
        // this file keeps it off: it is every project's, so no project's environment decides it.
        let off = doze_projects::shared::names_off(&root.join("home"));
        std::fs::create_dir_all(off.parent().unwrap()).unwrap();
        std::fs::write(off, "").unwrap();
        Sandbox { root }
    }
    pub(crate) fn home(&self) -> PathBuf {
        self.root.join("home")
    }
    pub(crate) fn project(&self) -> PathBuf {
        self.root.join("project")
    }
    pub(crate) fn registry(&self) -> PathBuf {
        self.root.join("registry")
    }
    /// The built doze, to start in this home.
    #[allow(dead_code)]
    pub(crate) fn program(&self) -> PathBuf {
        program::wrapped(&self.root, &self.home())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The engine majors a fixture module's releases serve.
fn majors(module: &str) -> [&'static str; 2] {
    if module == "recorddb" {
        ["17", "18"]
    } else {
        ["8", "9"]
    }
}

/// A module's fixture index: its releases (version, protocol, oldest doze), stable at the last, each artifact signed.
pub(crate) fn index_for(module: &str, releases: &[(&str, i64, &str)]) -> Index {
    let key = test_key();
    let mut idx = Index {
        module: module.into(),
        namespace: "doze".into(),
        releases: BTreeMap::new(),
        channels: BTreeMap::from([("stable".into(), releases.last().unwrap().0.into())]),
        serial: 20_261_226_000_001,
    };
    for (v, protocol, doze) in releases {
        let artifacts = TRIPLES
            .iter()
            .map(|t| {
                let sha = archive_sha(module, v);
                let url = format!("https://example.invalid/{module}-{v}-{t}.tar.gz");
                (
                    t.to_string(),
                    Artifact {
                        sig: sign_hex(&key, &sha),
                        sha256: sha,
                        url,
                    },
                )
            })
            .collect();
        let engines = majors(module).iter().map(|m| m.to_string()).collect();
        idx.releases.insert(
            v.to_string(),
            Release {
                protocol: *protocol,
                engines,
                artifacts,
                doze: doze.to_string(),
            },
        );
    }
    idx
}

/// The index as the registry serves it, sealed (each value is JSON, which is YAML too).
pub(crate) fn index_text(idx: &Index) -> String {
    let releases: serde_json::Map<String, serde_json::Value> = idx
        .releases
        .iter()
        .map(|(v, r)| {
            let arts: serde_json::Map<String, serde_json::Value> = r
                .artifacts
                .iter()
                .map(|(t, a)| (t.clone(), serde_json::json!({"url": a.url, "sha256": a.sha256, "sig": a.sig})))
                .collect();
            let mut rel = serde_json::json!({"protocol": r.protocol, "engines": r.engines, "artifacts": arts});
            if !r.doze.is_empty() {
                rel["doze"] = r.doze.clone().into();
            }
            (v.clone(), rel)
        })
        .collect();
    let text = format!(
        "schema: 1\nmodule: {}\nnamespace: {}\nreleases: {}\nchannels: {}\nserial: {}\n",
        idx.module,
        idx.namespace,
        serde_json::Value::Object(releases),
        serde_json::json!(idx.channels),
        idx.serial,
    );
    let sig = sign_hex(&test_key(), &seal::message(text.as_bytes()));
    format!("{text}seal: {sig}\n")
}

const VIEWDB_META: &str = "title: Viewdb\ntagline: In-memory cache, Redis-compatible.\ncategory: cache\nengine: viewdb\nport: 6379\nexample: |-\n    viewdb \"cache\" {\n      version   = 9\n      maxmemory = \"256mb\"\n    }\ndescription: A local Viewdb server, the open-source Redis fork. Any redis client works.\nexampleLabel: cache\ndefaultVersion: \"9\"\ndetect:\n    packages:\n        go: [github.com/redis/go-redis, github.com/gomodule/redigo]\n        npm: [redis, ioredis]\n    images: [redis, viewdb/viewdb]\n    env:\n        REDIS_URL: url\n        CACHE_ADDR: address\nconfig:\n    arguments:\n        - name: version\n          type: number\n          desc: Engine major to run, 8 or 9.\n          required: true\n        - name: maxmemory_policy\n          type: string\n          default: noeviction\n          desc: Eviction policy.\n        - name: snapshot_on_sleep\n          type: bool\n          default: \"false\"\n          desc: Save before sleeping.\n          since: 0.3.0\n";

const RECORDDB_META: &str = "title: Recorddb\ntagline: The relational database.\ncategory: database\nengine: recorddb\nport: 5432\nexample: recorddb \"db\" { version = 17 }\ndescription: A real Recorddb per service.\nexampleLabel: db\ndefaultVersion: \"18\"\ndetect:\n    packages:\n        go: [example.com/recorddb-go]\n        npm: [recorddb]\n    images: [recorddb]\n    env:\n        RECORDDB_URL: url\nconfig:\n    arguments:\n        - name: version\n          type: number\n          required: true\n    blocks:\n        - name: database\n          label: name\n          desc: A database to create.\n          arguments:\n            - name: owner\n              type: string\n";

/// Writes the fixture registry: viewdb (0.2.1 on protocol 1, 0.3.0 on protocol 2), recorddb 0.2.5, the catalog, the
/// namespace key and a release file for doze 9.9.9.
pub(crate) fn write_registry(dir: &Path) {
    let key = test_key();
    let viewdb = index_for("viewdb", &[("0.2.1", 1, ""), ("0.3.0", 2, "0.3.0")]);
    let recorddb = index_for("recorddb", &[("0.2.5", 2, "")]);
    write(&dir.join("doze/viewdb/index.yaml"), &index_text(&viewdb));
    write(&dir.join("doze/viewdb/meta.yaml"), VIEWDB_META);
    write(
        &dir.join("doze/recorddb/index.yaml"),
        &index_text(&recorddb),
    );
    write(&dir.join("doze/recorddb/meta.yaml"), RECORDDB_META);
    let public = base64ct::Base64::encode_string(key.verifying_key().as_bytes());
    write(
        &dir.join("doze/keys.json"),
        &format!("{{\"namespace\":\"doze\",\"key\":\"{public}\"}}"),
    );
    write(
        &dir.join("index.json"),
        r#"{"namespaces":{"doze":{"modules":{"viewdb":{},"recorddb":{}}}}}"#,
    );
    write_latest(dir, latest::PATH, "9.9.9");
}

/// A signed release file at `path` in the registry, naming `version`.
pub(crate) fn write_latest(dir: &Path, path: &str, version: &str) {
    let l = Latest {
        version: version.into(),
        news: vec!["viewdb sleeps with a snapshot".into()],
        security: false,
    };
    let sig = sign_hex(&test_key(), &latest::message(&l));
    write(
        &dir.join(path),
        &format!(
            "schema: 1\nversion: {version}\nnews:\n  - viewdb sleeps with a snapshot\nsecurity: false\nsignature: {sig}\n"
        ),
    );
}

/// The project's lock pinning viewdb 0.2.1 and recorddb 0.2.5 with the fixture's hashes (`tamper` changes viewdb's
/// for this platform, so the mismatch named is the one that matters here, on every platform).
pub(crate) fn lock_text(tamper: bool) -> String {
    let mut out = String::from("doze: 0.2.1\nengines: {}\nmodules:\n");
    for (m, v, p) in [("recorddb", "0.2.5", 2), ("viewdb", "0.2.1", 1)] {
        let [a, b] = majors(m);
        out.push_str(&format!("    doze/{m}:\n        version: {v}\n        protocol: {p}\n        engines:\n            - \"{a}\"\n            - \"{b}\"\n        hashes:\n"));
        for t in TRIPLES {
            let sha = if tamper && m == "viewdb" && *t == doze_cli::platform::triple() {
                "0".repeat(64)
            } else {
                archive_sha(m, v)
            };
            out.push_str(&format!("            {t}: sha256:{sha}\n"));
        }
    }
    out
}

pub(crate) type RootHere =
    Box<dyn Fn(&doze_names::setup::Plan) -> Result<(), doze_cli::ctx::Refused>>;
pub(crate) type AtAsked = Box<dyn Fn(&str)>;
pub(crate) type Programs = Box<dyn Fn(&str, &[String]) -> Option<(i32, String)>>;

/// A host for in-process runs: the environment is a map, and nothing is started.
#[derive(Default)]
pub(crate) struct FakeHost {
    pub env: HashMap<String, String>,
    pub spawned: RefCell<Vec<Vec<String>>>,
    pub opened: RefCell<Vec<String>>,
    pub browser_fails: bool,
    /// A clock that stands still (`@ now`).
    pub now: Option<SystemTime>,
    /// What `watch_interrupt` hands out, so a test can press Ctrl-C.
    pub interrupt: doze_os::interrupt::Interrupt,
    /// Standard output's reader is gone.
    pub reader_gone: bool,
    /// Where the machine's system files are (`/etc/resolver`, the launchd job): never the real ones.
    pub system: Option<PathBuf>,
    /// Each privileged script handed over: what it is for, the script, whether the system's prompt was asked for.
    pub privileged: RefCell<Vec<(String, String, bool)>>,
    /// The person's parts of each plan handed over, as `before` then `after` root's script (macOS's trust dialog).
    pub as_you: RefCell<Vec<(String, String)>>,
    /// What the privileged runner answers (`None`: it ran).
    pub refuse: Option<doze_cli::ctx::Refused>,
    /// The Applications folders the host reports (`@ app`: a Doze.app in the sandbox).
    pub apps: Vec<PathBuf>,
    /// What the person types, a line per question asked (`read_line`); none left: the input ended.
    pub answers: RefCell<std::collections::VecDeque<String>>,
    /// What happens on the computer while a question waits for its answer.
    pub at_question: Option<Box<dyn Fn()>>,
    /// `@ privileged-runs`: root's scripts run by `/bin/sh` as this user (every path in them under the sandbox).
    pub run_scripts: bool,
    /// Stands in for root: given each plan instead of `run_scripts`.
    pub root: Option<RootHere>,
    /// Answers for the programs doze asks (`launchctl`, `dpkg-query`); none: nothing is run.
    pub programs: Option<Programs>,
    /// The number of steps after which the person presses Ctrl-C.
    pub stop_after: std::cell::Cell<Option<usize>>,
    /// What lives as long as the host (a scripted containers engine).
    pub keep: RefCell<Vec<Box<dyn std::any::Any>>>,
    /// The program `up` starts as the daemon (`None`: nothing is started).
    pub daemon_exe: Option<PathBuf>,
    /// This user's doze programs that run (never the machine's own).
    pub processes: Vec<doze_cli::ctx::Process>,
    /// The processes cannot be listed.
    pub unlisted: bool,
    /// What happens on the computer when the host is asked for a variable, by its name, or for the `processes`.
    pub at_asked: Option<AtAsked>,
    /// The person's own doze home (`None`: none, never the real one).
    pub person_home: Option<PathBuf>,
    /// What the system's resolver listing (macOS `scutil --dns`) says after a script (`None`: it cannot be asked).
    pub listed: RefCell<Option<Vec<String>>>,
    /// The repair helper as a stand-in: each verb asked for; what it answers (`None`: there is none); the listing a
    /// reload leaves; the file another verb writes (under the sandbox), as fixd would.
    pub fixd_asked: RefCell<Vec<doze_names::fixd::Verb>>,
    pub fixd_answer: Option<doze_names::fixd_client::Asked>,
    pub listed_after_reload: Option<Vec<String>>,
    pub fixd_writes: Option<(PathBuf, String)>,
    /// This doze's own program (`None`: a Homebrew path that is not there, so doctor has no PATH line).
    pub exe: Option<PathBuf>,
    /// The doze version `update` and its line judge (`@ version`); `None`: 0.2.1, the Homebrew doze `exe` names.
    pub version: Option<String>,
}

impl Host for FakeHost {
    fn var(&self, name: &str) -> Option<String> {
        if let Some(happens) = &self.at_asked {
            happens(name);
        }
        self.env.get(name).cloned()
    }
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        let env = self.env.clone();
        std::sync::Arc::new(move |name: &str| env.get(name).cloned())
    }
    fn open_url(&self, url: &str) -> std::io::Result<()> {
        self.opened.borrow_mut().push(url.to_string());
        if self.browser_fails {
            Err(std::io::Error::other("no browser here"))
        } else {
            Ok(())
        }
    }
    /// The environment it was given is recorded first, as `env K=V…`.
    fn run_env(
        &self,
        program: &std::path::Path,
        args: &[String],
        env: &[(String, String)],
    ) -> std::io::Result<u8> {
        if !env.is_empty() {
            let mut line = vec!["env".to_owned()];
            line.extend(env.iter().map(|(k, v)| format!("{k}={v}")));
            self.spawned.borrow_mut().push(line);
        }
        self.run(program, args)
    }
    fn run(&self, program: &std::path::Path, args: &[String]) -> std::io::Result<u8> {
        let name = program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut line = vec![format!("run {name}")];
        line.extend(args.iter().cloned());
        self.spawned.borrow_mut().push(line);
        Ok(0)
    }
    fn applications(&self) -> Vec<PathBuf> {
        self.apps.clone()
    }
    fn spawn_background(&self, args: &[&str]) -> std::io::Result<()> {
        self.spawned
            .borrow_mut()
            .push(args.iter().map(|a| a.to_string()).collect());
        Ok(())
    }
    fn exe(&self) -> Option<PathBuf> {
        self.exe
            .clone()
            .or_else(|| Some(PathBuf::from("/opt/homebrew/Cellar/doze/0.2.1/bin/doze")))
    }
    fn version(&self) -> &str {
        self.version.as_deref().unwrap_or("0.2.1")
    }
    fn now(&self) -> SystemTime {
        self.now.unwrap_or_else(SystemTime::now)
    }
    fn reader_gone(&self) -> bool {
        self.reader_gone
    }
    fn watch_interrupt(&self) -> doze_os::interrupt::Interrupt {
        self.interrupt.clone()
    }
    fn setup_paths(&self) -> doze_names::setup::Paths {
        doze_names::setup::Paths::under(&self.system_file("/"))
    }
    fn system_file(&self, path: &str) -> PathBuf {
        let root = self.system.clone();
        root.unwrap_or_else(|| "/nonexistent/doze-test-root".into())
            .join(path.trim_start_matches('/'))
    }
    fn privileged(
        &self,
        plan: &doze_names::setup::Plan,
        prompt: bool,
    ) -> Result<(), doze_cli::ctx::Refused> {
        self.privileged
            .borrow_mut()
            .push((plan.what.clone(), plan.script.clone(), prompt));
        self.as_you
            .borrow_mut()
            .push((plan.as_user_before.clone(), plan.as_user.clone()));
        if let Some(r) = self.refuse.clone() {
            return Err(r);
        }
        if let Some(root) = &self.root {
            root(plan)?;
        }
        if self.run_scripts {
            fixture_run::run_as_root_here(&plan.script)?;
        }
        // A stand-in keychain on this thread takes the plan as macOS would (tests/trust_table.rs).
        let applied = doze_names::trust_store::fake::with(|s| {
            [&plan.as_user_before, &plan.script, &plan.as_user]
                .iter()
                .try_for_each(|part| s.apply(part))
        });
        match applied {
            Some(Err(why)) => Err(doze_cli::ctx::Refused::Failed(why)),
            _ => Ok(()),
        }
    }
    /// A page that a tool of the system is to open is opened here; of the others only the test's own are there.
    fn output(
        &self,
        program: &std::path::Path,
        args: &[String],
    ) -> std::io::Result<(i32, Vec<u8>)> {
        if matches!(program.to_str(), Some("open" | "xdg-open")) {
            self.opened.borrow_mut().extend(args.iter().cloned());
            return Ok((0, Vec::new()));
        }
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        let said = self.programs.as_ref().and_then(|p| p(&name, args));
        said.map(|(code, out)| (code, out.into_bytes()))
            .ok_or_else(|| std::io::ErrorKind::NotFound.into())
    }
    fn stopped(&self, interrupt: &doze_os::interrupt::Interrupt) -> bool {
        match self.stop_after.get() {
            Some(0) => true,
            Some(n) => {
                self.stop_after.set(Some(n - 1));
                false
            }
            None => interrupt.raised(),
        }
    }
    fn settle(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
    fn dns_listed(&self) -> Option<Vec<String>> {
        self.listed.borrow().clone()
    }
    fn fixd(&self, verb: doze_names::fixd::Verb) -> doze_names::fixd_client::Asked {
        use doze_names::{fixd::Verb, fixd_client::Asked};
        self.fixd_asked.borrow_mut().push(verb);
        let answer = self.fixd_answer.clone().unwrap_or(Asked::NotInstalled);
        let done = matches!(answer, Asked::Done(_));
        if done && verb == Verb::Reload && self.listed_after_reload.is_some() {
            *self.listed.borrow_mut() = self.listed_after_reload.clone();
        } else if let (true, Some((path, text))) = (done, &self.fixd_writes) {
            std::fs::write(path, text).unwrap();
        }
        answer
    }
    fn ask(&self) -> Option<bool> {
        self.read_line().map(|said| said == "y")
    }
    fn read_line(&self) -> Option<String> {
        self.at_question.iter().for_each(|f| f());
        self.answers.borrow_mut().pop_front()
    }
    fn who_is_there(
        &self,
        _: &str,
        _: Vec<(String, String)>,
    ) -> std::collections::BTreeMap<String, String> {
        std::collections::BTreeMap::new()
    }
    fn daemon_exe(&self) -> Option<PathBuf> {
        self.daemon_exe.clone()
    }
    fn processes(&self) -> std::io::Result<Vec<doze_cli::ctx::Process>> {
        if let Some(happens) = &self.at_asked {
            happens("processes");
        }
        if self.unlisted {
            return Err(std::io::Error::other("no list"));
        }
        let mut all = self.processes.clone();
        // A daemon that a test started may be gone by now.
        all.retain(|p| {
            p.args.get(1).is_none_or(|a| a != "__daemon") || doze_os::process::alive(p.pid)
        });
        Ok(all)
    }
    fn person_home(&self) -> Option<PathBuf> {
        self.person_home.clone()
    }
}

// In-process runs (`run`, `run_in`, `run_dzc`, `Ran`): a file of its own, for the 450-line limit (xtask lint-size).
#[path = "fixture_run.rs"]
mod fixture_run;
#[path = "program.rs"]
pub(crate) mod program;
#[allow(unused_imports)] // WHY: each test binary uses some of them
pub(crate) use fixture_run::{
    DZC, Printed, Ran, run, run_dzc, run_dzc_alone, run_in, run_printing, run_typed, typed,
};
