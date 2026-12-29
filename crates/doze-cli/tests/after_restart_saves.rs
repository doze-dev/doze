//! Files that are saved in a project that came back asleep after a restart: a save starts nothing, the first use has what is
//! saved by then, and from there on a save counts as ever. The built `doze` with its real daemon.
#![cfg(unix)] // WHY: the login item and the boot id are not made for Windows yet
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(dead_code)]
#[path = "support/computer.rs"]
mod computer;
#[path = "support/program.rs"]
mod program;

use computer::{Computer, On, until};
use std::net::TcpStream;
use std::time::Duration;

/// Long enough for a save to be seen, and for anything that starts by itself to have started.
const A_WHILE: Duration = Duration::from_secs(2);

/// A project whose web writes down with which key and which code each of its starts was.
fn project(c: &Computer) -> On<'_> {
    let p = c.project("shop");
    std::fs::create_dir_all(p.dir.join("src")).unwrap();
    p.save("app.env", "KEY=one");
    p.save("src/a.txt", "a");
    p.hcl("");
    p
}

impl On<'_> {
    fn hcl(&self, more: &str) {
        let run = "echo $KEY $(cat src/a.txt) >> starts; echo up; exec sleep 600";
        let hcl = format!(
            "app \"web\" {{\n  run      = \"{run}\"\n  port     = {}\n  ready    = log(\"up\")\n  env_file = \"app.env\"\n  watch    = [\"src/**\"]\n}}\n{more}",
            self.port
        );
        std::fs::write(self.dir.join("doze.hcl"), hcl).unwrap();
    }

    fn save(&self, file: &str, text: &str) {
        std::fs::write(self.dir.join(file), format!("{text}\n")).unwrap();
    }

    fn starts(&self) -> Vec<String> {
        let all = std::fs::read_to_string(self.dir.join("starts")).unwrap_or_default();
        all.lines().map(str::to_owned).collect()
    }

    fn starts_are(&self, all: &[&str]) {
        until("the last start", || self.starts().len() >= all.len());
        std::thread::sleep(A_WHILE);
        assert_eq!(self.starts(), all);
    }

    fn uses(&self) {
        drop(TcpStream::connect(("127.0.0.1", self.port)).expect("nothing answers"));
    }
}

#[test]
fn a_save_wakes_nothing_and_counts_from_the_first_use_on() {
    let c = Computer::new("saves");
    let p = project(&c);
    assert!(p.doze(&["up"]).ok);
    p.starts_are(&["one a"]);
    p.power_loss();
    c.restarts();
    assert!(p.runs());
    p.save("app.env", "KEY=two");
    p.save("src/a.txt", "b");
    p.starts_are(&["one a"]);
    p.uses();
    p.starts_are(&["one a", "two b"]);
    p.save("app.env", "KEY=three");
    p.starts_are(&["one a", "two b", "three b"]);
    p.save("src/a.txt", "c");
    p.starts_are(&["one a", "two b", "three b", "three c"]);
    // A person's `doze up` takes an edit, and nothing before that does.
    p.hcl("\napp \"new\" {\n  run = \"exec sleep 600\"\n}\n");
    p.starts_are(&["one a", "two b", "three b", "three c"]);
}
