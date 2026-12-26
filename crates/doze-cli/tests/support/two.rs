//! Two projects in one doze home that ask for one shared container, each with real daemons. The containers
//! engine is a scripted one: it has their image and no container, and makes none.

use super::{fixture, setup};
use doze_containers_client::fake::FakeEngine;
use doze_projects::StackKey;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::Command;

/// The projects `market` and `shop` in one doze home, and the port of their container: one that is free here, for the
/// tests run side by side and names are off.
pub(crate) struct Two(
    pub(crate) fixture::Sandbox,
    pub(crate) u16,
    #[allow(dead_code, reason = "it answers for as long as it is here")] pub(crate) FakeEngine,
);

/// It has `postgres:18`, and refuses to make a container.
pub(crate) const ENGINE: &str = r#"{"hello": {"proto": 1, "version": "0.1.10"}}
{"on": "container.inspect", "repeat": true, "frames": [{"err": {"code": "not-found", "message": "no such container"}}]}
{"on": "volume.list", "repeat": true, "frames": [{"ok": {"volumes": []}}]}
{"on": "volume.create", "repeat": true, "frames": [{"ok": {"done": {}}}]}
{"on": "image.pull", "repeat": true, "frames": [{"err": {"code": "not-found", "message": "there is no such image"}}]}
{"on": "image.list", "repeat": true, "frames": [{"ok": {"images": [{"digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "references": ["docker.io/library/postgres:18"], "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}}]}"#;

impl Drop for Two {
    fn drop(&mut self) {
        let home = self.0.home();
        let keys = ["market", "shop", "wiki"].map(|p| StackKey::for_config(&home, &self.config(p)));
        for key in keys.into_iter().chain([doze_projects::shared::key(&home)]) {
            if let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

/// What a run gave: its code, and stdout and stderr as one text.
pub(crate) struct Said(pub(crate) Option<i32>, pub(crate) String);

impl Two {
    pub(crate) fn new() -> Two {
        Two::on(ENGINE)
    }

    /// With an engine that answers by `script`.
    pub(crate) fn on(script: &str) -> Two {
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        let sandbox = setup::prepare(&[]).0;
        let engine = FakeEngine::start(&sandbox.home().join("containers/run"), script).unwrap();
        let two = Two(sandbox, port, engine);
        two.write("market", "one-secret");
        two.write("shop", "other-secret");
        two
    }

    pub(crate) fn config(&self, project: &str) -> PathBuf {
        self.0.root.join(project).join("doze.hcl")
    }

    pub(crate) fn write(&self, project: &str, password: &str) {
        self.write_with(project, password, "");
    }

    /// The same, with `more` in the container's block.
    pub(crate) fn write_with(&self, project: &str, password: &str, more: &str) {
        let (config, port) = (self.config(project), self.1);
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let hcl = format!(
            "stack = \"{project}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n\ncontainer \"db\" {{\n  image  = \"postgres:18\"\n  port   = {port}\n  shared = true\n  env    = {{ POSTGRES_PASSWORD = \"{password}\" }}\n{more}}}\n"
        );
        std::fs::write(config, hcl).unwrap();
    }

    pub(crate) fn command(&self, project: &str, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_doze"));
        c.args(args)
            .current_dir(self.config(project).parent().unwrap())
            .env("DOZE_HOME", self.0.home())
            .env("DOZE_CONTAINERS_RUN", self.0.home().join("containers/run"))
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .env_remove("CI");
        c
    }

    /// `doze <args>` in the folder of `project`. It says no value of `env`, whatever it says.
    pub(crate) fn doze(&self, project: &str, args: &[&str]) -> Said {
        let out = self
            .command(project, args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        let text = String::from_utf8_lossy(&text).into_owned();
        assert!(
            !text.contains("-secret"),
            "{args:?} says a password: {text}"
        );
        Said(out.status.code(), text)
    }

    pub(crate) fn ok(&self, project: &str, args: &[&str]) -> String {
        let Said(code, text) = self.doze(project, args);
        assert_eq!(code, Some(0), "{project}: doze {args:?}\n{text}");
        text
    }

    /// `doze <args>` in `project` is refused, and says who has it with what other setting.
    pub(crate) fn refused(&self, project: &str, other: &str, args: &[&str]) -> String {
        let Said(code, text) = self.doze(project, args);
        assert_ne!(code, Some(0), "{project}: doze {args:?}\n{text}");
        for words in [
            &format!("{other} uses the shared container"),
            "POSTGRES_PASSWORD",
            "doze up --change-shared",
            "shared_name",
        ] {
            assert!(text.contains(words), "{args:?}: {words:?} in {text}");
        }
        text
    }

    pub(crate) fn runs(&self, project: &str) -> bool {
        let key = StackKey::for_config(&self.0.home(), &self.config(project));
        doze_projects::daemon_pid(&key).is_some_and(|p| p.alive)
    }
}

impl Two {
    /// `doze <args>` in `project` at a terminal, where the person types `answer`: its code, and what it drew.
    pub(crate) fn typed(&self, project: &str, args: &[&str], answer: &str) -> Said {
        let mut pty = doze_os::pty::open().unwrap();
        let mut cmd = self.command(project, args);
        cmd.stdin(pty.terminal.try_clone().unwrap())
            .stdout(pty.terminal.try_clone().unwrap())
            .stderr(pty.terminal.try_clone().unwrap());
        pty.controller
            .write_all(format!("{answer}\n").as_bytes())
            .unwrap();
        let mut child = cmd.spawn().unwrap();
        drop(cmd);
        drop(pty.terminal);
        let reader = std::thread::spawn(move || {
            let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
            while let Ok(n @ 1..) = pty.controller.read(&mut buf) {
                all.extend_from_slice(&buf[..n]);
            }
            all
        });
        let code = child.wait().unwrap().code();
        let drawn = String::from_utf8_lossy(&reader.join().unwrap()).into_owned();
        Said(code, drawn)
    }
}
