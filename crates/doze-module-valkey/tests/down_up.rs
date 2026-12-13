//! A key written before `doze down` is there after the next `doze up`, end to end with real processes: the daemon is
//! this test program run as `doze __daemon` (and its downloads as `doze __fetch`), the valkey module comes from a
//! registry signed here, valkey itself (`DOZE_VALKEY_BINDIR`, from doze-binaries) from a mirror on disk. The server's
//! log says it saved on its way out because doze asked it to (`SHUTDOWN SAVE`), and nothing was killed. The
//! 2026-11-28 market valkey got SIGTERM at `down`, had not saved 8 s later, and was killed with its keys.
//!
//! A test of its own (`harness = false`): the program must answer `__daemon` and `__fetch` as `doze` does. Without the
//! valkey build it skips, unless `DOZE_ACCEPTANCE=1` says a skip is a failure (as the module's acceptance tests do).

#[cfg(unix)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(doze_daemon::ctl::ARG) => {
            let rest: Vec<String> = args.get(2..).unwrap_or_default().to_vec();
            std::process::exit(
                match doze_daemon::entry::main(&rest, &doze_cli::ctx::build()) {
                    std::process::ExitCode::SUCCESS => 0,
                    _ => 1,
                },
            );
        }
        Some(doze_cli::fetch_child::ARG) => std::process::exit(i32::from(fetch())),
        Some(test::INNER) => test::run(),
        _ => test::outer(),
    }
}

#[cfg(not(unix))]
fn main() {
    // Valkey ships for macOS and Linux only.
}

/// The download child, with the test registry's key in place of the built-in one.
#[cfg(unix)]
fn fetch() -> u8 {
    let Ok(home) = doze_os::home::doze_home() else {
        return 1;
    };
    let registry = doze_cli::registry::Config {
        bases: doze_fetch::registry::bases_from_env(),
        key: test::key().verifying_key(),
        budget: std::time::Duration::from_secs(5),
    };
    doze_cli::fetch_child::serve(&home, registry)
}

#[cfg(unix)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]
mod test {
    use base64ct::{Base64, Encoding};
    use ed25519_dalek::{Signer, SigningKey};
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;

    pub(crate) fn key() -> SigningKey {
        SigningKey::from_bytes(&[9u8; 32])
    }

    fn sign_hex(hex: &str) -> String {
        Base64::encode_string(&key().sign(hex.as_bytes()).to_bytes())
    }

    /// `files` (archive path, source) as a gzipped tar of `bin/`; its sha256.
    fn archive(dir: &Path, name: &str, files: &[(&str, PathBuf)]) -> String {
        let stage = dir.join(format!("{name}.stage"));
        for (inside, from) in files {
            let to = stage.join(inside);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(from, &to).unwrap();
        }
        let out = dir.join(name);
        let ok = Command::new("tar")
            .arg("czf")
            .arg(&out)
            .arg("-C")
            .arg(&stage)
            .arg("bin")
            .status()
            .unwrap()
            .success();
        assert!(ok, "tar");
        std::fs::remove_dir_all(&stage).unwrap();
        doze_fetch::registry::signed::sha256_hex(&std::fs::read(&out).unwrap())
    }

    /// The registry (doze/valkey, this build, signed with [`key`]) and the engine mirror (valkey 9 from `bin_dir`).
    fn publish(root: &Path, bin_dir: &Path) {
        use doze_fetch::registry::index::{self, Artifact, Index, Release};
        let triple = doze_fetch::triple();
        let reg = root.join("registry/doze/valkey");
        std::fs::create_dir_all(&reg).unwrap();
        let file = format!("valkey-plugin-0.1.0-{triple}.tar.gz");
        let plugin = PathBuf::from(env!("CARGO_BIN_EXE_doze-module-valkey"));
        let sha = archive(&reg, &file, &[("bin/valkey-plugin", plugin)]);
        let mut idx = Index {
            module: "valkey".into(),
            namespace: "doze".into(),
            channels: Some([("stable".to_string(), "0.1.0".to_string())].into()),
            ..Index::default()
        };
        idx.releases.insert(
            "0.1.0".into(),
            Release {
                protocol: i64::from(doze_module::proto::version::CURRENT.major),
                engines: vec!["9".into()],
                artifacts: [(
                    triple.to_string(),
                    Artifact {
                        url: file,
                        sig: sign_hex(&sha),
                        sha256: sha,
                    },
                )]
                .into(),
                doze: String::new(),
            },
        );
        idx.signature = sign_hex(&doze_fetch::registry::signed::sha256_hex(
            index::payload(&idx).as_bytes(),
        ));
        let release = &idx.releases["0.1.0"];
        let art = &release.artifacts[&triple];
        let text = serde_json::json!({
            "schema": 1, "module": "valkey", "namespace": "doze", "channels": idx.channels,
            "signature": idx.signature,
            "releases": {"0.1.0": {"protocol": release.protocol, "engines": release.engines,
                "artifacts": {triple.clone(): {"url": art.url, "sha256": art.sha256, "sig": art.sig}}}},
        });
        std::fs::write(reg.join("index.yaml"), text.to_string()).unwrap();

        let mirror = root.join("mirror/valkey");
        std::fs::create_dir_all(&mirror).unwrap();
        let full = "9.1.1";
        let name = format!("valkey-{full}-{triple}.tar.gz");
        let files = [
            ("bin/valkey-server", bin_dir.join("valkey-server")),
            ("bin/valkey-cli", bin_dir.join("valkey-cli")),
        ];
        let sha = archive(&mirror, &name, &files);
        std::fs::write(
            mirror.join("index.yaml"),
            format!(
                "engines:\n  valkey:\n    versions:\n      \"9\": {full}\n    artifacts:\n      {full}:\n        {triple}:\n          url: {name}\n          sha256: {sha}\n"
            ),
        )
        .unwrap();
    }

    /// The machine as the CLI sees it, the daemon's program being this one.
    struct Here;

    impl doze_cli::Host for Here {
        fn var(&self, name: &str) -> Option<String> {
            std::env::var(name).ok()
        }
        // Reads the process environment, the same one `var` reads.
        fn env_lookup(&self) -> doze_cli::EnvLookup {
            doze_cli::process_env()
        }
        fn open_url(&self, _url: &str) -> std::io::Result<()> {
            Ok(())
        }
        fn spawn_background(&self, _args: &[&str]) -> std::io::Result<()> {
            Ok(())
        }
        fn exe(&self) -> Option<PathBuf> {
            std::env::current_exe().ok()
        }
    }

    /// `doze <args>` from `dir`: its code, stdout and stderr.
    fn doze(dir: &Path, args: &[&str]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut ctx = doze_cli::Ctx {
            host: &Here,
            out: &mut out,
            err: &mut err,
            term: doze_cli::Terminals::default(),
            home: doze_os::home::doze_home().unwrap(),
            cwd: dir.to_path_buf(),
            registry: doze_cli::registry::Config {
                bases: doze_fetch::registry::bases_from_env(),
                key: key().verifying_key(),
                budget: Duration::from_secs(5),
            },
            now: std::time::SystemTime::now(),
        };
        let mut argv: Vec<std::ffi::OsString> = vec!["doze".into()];
        argv.extend(args.iter().map(Into::into));
        let code = doze_cli::run(argv, &mut ctx).code();
        let s = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        (code, s(out), s(err))
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// `commands` (RESP, already encoded) through doze's own address, which wakes the instance, as a client sends them;
    /// what came back once it is `lines` lines.
    fn exchange(port: u16, commands: &[u8], lines: usize) -> String {
        let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        c.write_all(commands).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 256];
        while got.windows(2).filter(|w| w == b"\r\n").count() < lines {
            let n = c.read(&mut buf).unwrap();
            assert!(n > 0, "the connection closed: {got:?}");
            got.extend_from_slice(&buf[..n]);
        }
        String::from_utf8_lossy(&got).into_owned()
    }

    const AUTH: &[u8] = b"*2\r\n$4\r\nAUTH\r\n$6\r\ns3cret\r\n";

    /// Every log line the stack's daemon kept for `instance`, across its runs.
    fn instance_log(home: &Path, instance: &str) -> String {
        let mut text = String::new();
        let mut dirs = vec![home.to_path_buf()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p
                    .parent()
                    .is_some_and(|parent| parent.ends_with(Path::new("logs").join(instance)))
                {
                    text.push_str(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
                }
            }
        }
        text
    }

    /// Stops what the test started, by exact pid, however it ends.
    struct Reap(Vec<u32>);

    impl Drop for Reap {
        fn drop(&mut self) {
            for pid in self
                .0
                .iter()
                .copied()
                .filter(|p| doze_os::process::alive(*p))
            {
                let _ = doze_os::process::terminate(pid);
            }
        }
    }

    /// The argument the test runs itself with, its environment set (the daemon and the download children inherit it).
    pub(crate) const INNER: &str = "__valkey_down_up";

    /// Publishes the registry and the mirror, then runs [`run`] in a process of its own with the environment pointing
    /// at them; its exit code is this one's.
    pub(crate) fn outer() {
        let required = std::env::var("DOZE_ACCEPTANCE").is_ok_and(|v| v == "1");
        let Some(bin_dir) = std::env::var_os("DOZE_VALKEY_BINDIR").map(PathBuf::from) else {
            assert!(
                !required,
                "DOZE_ACCEPTANCE=1 and DOZE_VALKEY_BINDIR is not set: no valkey build to test"
            );
            println!("down_up: skipped (no DOZE_VALKEY_BINDIR)");
            return;
        };
        // A short root: the control socket's path must fit a Unix socket's.
        let root = PathBuf::from(format!("/tmp/dzvk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        publish(&root, &bin_dir);
        let status = Command::new(std::env::current_exe().unwrap())
            .arg(INNER)
            .env("DZVK_ROOT", &root)
            .env("DOZE_HOME", root.join("home"))
            .env("DOZE_REGISTRY", root.join("registry"))
            .env(
                "DOZE_MIRROR",
                format!("file://{}", root.join("mirror").display()),
            )
            .env("DOZE_ZONE", "off")
            .status()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        std::process::exit(status.code().unwrap_or(1));
    }

    pub(crate) fn run() {
        let root = PathBuf::from(std::env::var_os("DZVK_ROOT").unwrap());
        let home = root.join("home");
        let project = root.join("p");
        std::fs::create_dir_all(&project).unwrap();
        let port = free_port();
        // A password, so the stop has to authenticate (from its file, never a command line).
        std::fs::write(
            project.join("doze.hcl"),
            format!(
                "stack = \"keeps\"\n\nmodule valkey \"cache\" {{\n  version  = 9\n  port     = {port}\n  password = \"s3cret\"\n}}\n"
            ),
        )
        .unwrap();
        let key = doze_projects::StackKey::for_config(&home, &project.join("doze.hcl"));
        let pid = || doze_projects::daemon_pid(&key).map(|p| p.pid);

        let (code, out, err) = doze(&project, &["up"]);
        let mut reap = Reap(pid().into_iter().collect());
        assert_eq!(code, 0, "up: {out}{err}");
        let set = [AUTH, b"*3\r\n$3\r\nSET\r\n$4\r\nkept\r\n$4\r\nhere\r\n"].concat();
        assert_eq!(exchange(port, &set, 2), "+OK\r\n+OK\r\n");

        let (code, out, err) = doze(&project, &["down"]);
        assert_eq!(code, 0, "down: {out}{err}");
        let first = reap.0.first().copied();
        assert!(
            first.is_none_or(|p| !doze_os::process::alive(p)),
            "down stopped the daemon"
        );
        let log = instance_log(&home, "cache");
        assert!(log.contains("Saving the final RDB snapshot"), "{log}");
        assert!(log.contains("DB saved on disk"), "{log}");
        assert!(!log.contains("Received SIGTERM"), "{log}");
        let daemon_log = std::fs::read_to_string(key.log_file()).unwrap_or_default();
        assert!(!daemon_log.contains("SIGKILL"), "{daemon_log}");

        let (code, out, err) = doze(&project, &["up"]);
        reap.0.extend(pid());
        assert_eq!(code, 0, "up again: {out}{err}");
        let get = [AUTH, b"*2\r\n$3\r\nGET\r\n$4\r\nkept\r\n"].concat();
        assert_eq!(
            exchange(port, &get, 3),
            "+OK\r\n$4\r\nhere\r\n",
            "the key came back"
        );
        let (code, out, err) = doze(&project, &["down"]);
        assert_eq!(code, 0, "down: {out}{err}");
        drop(reap);
        println!("down_up: ok");
    }
}
