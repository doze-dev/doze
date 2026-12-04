//! What the tests run doze in: a sandbox (a temporary doze home, a project directory, a registry on disk), never
//! `~/.doze` and never the network; a registry signed with the throwaway key of the registry's conformance fixture;
//! and a host that records what doze asked it to start instead of starting it. Each test file uses part of it.
#![allow(dead_code)]

use base64ct::Encoding as _;
use doze_cli::registry::index::{self, Artifact, Index, Release};
use doze_cli::registry::latest::{self, Latest};
use doze_cli::registry::{self, Base, signed};
use doze_cli::{Ctx, Host, Terminals};
use ed25519_dalek::{Signer, SigningKey};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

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

/// A module's fixture index: its releases (version, protocol, oldest doze), stable at the last, all signed.
pub(crate) fn index_for(module: &str, releases: &[(&str, i64, &str)]) -> Index {
    let key = test_key();
    let mut idx = Index {
        module: module.into(),
        namespace: "doze".into(),
        releases: BTreeMap::new(),
        channels: Some(BTreeMap::from([(
            "stable".into(),
            releases.last().unwrap().0.into(),
        )])),
        signature: String::new(),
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
        let engines = vec!["8".to_string(), "9".to_string()];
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
    idx.signature = sign_hex(&key, &signed::sha256_hex(index::payload(&idx).as_bytes()));
    idx
}

/// The index as the registry serves it (JSON is YAML; the parser reads both).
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
    let v = serde_json::json!({
        "schema": 1, "module": idx.module, "namespace": idx.namespace,
        "releases": releases, "channels": idx.channels, "signature": idx.signature,
    });
    serde_json::to_string_pretty(&v).unwrap()
}

const VALKEY_META: &str = "title: Valkey\ntagline: In-memory cache, Redis-compatible.\ncategory: cache\nengine: valkey\nport: 6379\nexample: |-\n    valkey \"cache\" {\n      version   = 9\n      maxmemory = \"256mb\"\n    }\ndescription: A local Valkey server, the open-source Redis fork. Any redis client works.\nexampleLabel: cache\ndefaultVersion: \"9\"\ndetect:\n    packages:\n        go: [github.com/redis/go-redis, github.com/gomodule/redigo]\n        npm: [redis, ioredis]\n    images: [redis, valkey/valkey]\n    env:\n        REDIS_URL: url\n        CACHE_ADDR: address\nconfig:\n    arguments:\n        - name: version\n          type: number\n          desc: Engine major to run, 8 or 9.\n          required: true\n        - name: maxmemory_policy\n          type: string\n          default: noeviction\n          desc: Eviction policy.\n        - name: snapshot_on_sleep\n          type: bool\n          default: \"false\"\n          desc: Save before sleeping.\n          since: 0.3.0\n";

const POSTGRES_META: &str = "title: PostgreSQL\ntagline: The relational database.\ncategory: database\nengine: postgres\nport: 5432\nexample: postgres \"db\" { version = 17 }\ndescription: A real Postgres per service.\nexampleLabel: db\ndefaultVersion: \"18\"\ndetect:\n    packages:\n        go: [github.com/jackc/pgx, github.com/lib/pq]\n        npm: [pg]\n    images: [postgres]\n    env:\n        DATABASE_URL: url\nconfig:\n    arguments:\n        - name: version\n          type: number\n          required: true\n    blocks:\n        - name: database\n          label: name\n          desc: A database to create.\n          arguments:\n            - name: owner\n              type: string\n";

/// Writes the fixture registry: valkey (0.2.1 on protocol 1, 0.3.0 on protocol 2), postgres 0.2.5, the catalog, the
/// namespace key and a release file for doze 9.9.9.
pub(crate) fn write_registry(dir: &Path) {
    let key = test_key();
    let valkey = index_for("valkey", &[("0.2.1", 1, ""), ("0.3.0", 2, "0.3.0")]);
    let postgres = index_for("postgres", &[("0.2.5", 2, "")]);
    write(&dir.join("doze/valkey/index.yaml"), &index_text(&valkey));
    write(&dir.join("doze/valkey/meta.yaml"), VALKEY_META);
    write(
        &dir.join("doze/postgres/index.yaml"),
        &index_text(&postgres),
    );
    write(&dir.join("doze/postgres/meta.yaml"), POSTGRES_META);
    let public = base64ct::Base64::encode_string(key.verifying_key().as_bytes());
    write(
        &dir.join("doze/keys.json"),
        &format!("{{\"namespace\":\"doze\",\"key\":\"{public}\"}}"),
    );
    write(
        &dir.join("index.json"),
        r#"{"namespaces":{"doze":{"modules":{"valkey":{},"postgres":{}}}}}"#,
    );
    let l = Latest {
        version: "9.9.9".into(),
        news: vec!["valkey sleeps with a snapshot".into()],
        security: false,
    };
    let sig = sign_hex(&key, &signed::sha256_hex(latest::payload(&l).as_bytes()));
    write(
        &dir.join(latest::PATH),
        &format!(
            "schema: 1\nversion: 9.9.9\nnews:\n  - valkey sleeps with a snapshot\nsecurity: false\nsignature: {sig}\n"
        ),
    );
}

/// The project's lock pinning valkey 0.2.1 and postgres 0.2.5 with the fixture's hashes (`tamper` changes valkey's
/// for this platform, so the mismatch named is the one that matters here, on every platform).
pub(crate) fn lock_text(tamper: bool) -> String {
    let mut out = String::from("doze: 0.2.1\nengines: {}\nmodules:\n");
    for (m, v, p) in [("postgres", "0.2.5", 2), ("valkey", "0.2.1", 1)] {
        out.push_str(&format!("    doze/{m}:\n        version: {v}\n        protocol: {p}\n        engines:\n            - \"8\"\n            - \"9\"\n        hashes:\n"));
        for t in TRIPLES {
            let sha = if tamper && m == "valkey" && *t == doze_cli::platform::triple() {
                "0".repeat(64)
            } else {
                archive_sha(m, v)
            };
            out.push_str(&format!("            {t}: sha256:{sha}\n"));
        }
    }
    out
}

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
    /// The program `up` starts as the daemon (`None`: nothing is started).
    pub daemon_exe: Option<PathBuf>,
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
}

impl Host for FakeHost {
    fn var(&self, name: &str) -> Option<String> {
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
        Some(PathBuf::from("/opt/homebrew/Cellar/doze/0.2.1/bin/doze"))
    }
    fn now(&self) -> SystemTime {
        self.now.unwrap_or_else(SystemTime::now)
    }
    fn watch_interrupt(&self) -> doze_os::interrupt::Interrupt {
        self.interrupt.clone()
    }
    fn setup_paths(&self) -> doze_names::setup::Paths {
        doze_names::setup::Paths::under(
            self.system
                .as_deref()
                .unwrap_or(std::path::Path::new("/nonexistent/doze-test-root")),
        )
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
    fn read_line(&self) -> Option<String> {
        self.answers.borrow_mut().pop_front()
    }
    fn daemon_exe(&self) -> Option<PathBuf> {
        self.daemon_exe.clone()
    }
    fn person_home(&self) -> Option<PathBuf> {
        self.person_home.clone()
    }
}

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
