//! What a folder with no doze.hcl says it runs, for the empty folder's Found table. The reading is doze-detect's, which
//! `doze init` writes the file from, so the table shows the blocks the file will have; here it is only put in lines.

use doze_detect::Declared;
use std::path::Path;

/// One thing found: its name, where it came from, and the block it becomes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub where_: String,
    pub becomes: String,
}

/// What a folder suggests, by kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detected {
    pub apps: Vec<Found>,
    pub modules: Vec<Found>,
    pub containers: Vec<Found>,
    pub tasks: Vec<Found>,
}

impl Detected {
    /// Each kind found, counted: "2 apps", "1 module".
    pub fn counts(&self) -> Vec<String> {
        [
            (self.apps.len(), "app"),
            (self.modules.len(), "module"),
            (self.containers.len(), "container"),
            (self.tasks.len(), "task"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, w)| format!("{n} {w}{}", doze_display::plural(n as u64)))
        .collect()
    }

    /// Every line, apps first.
    pub fn items(&self) -> Vec<Found> {
        [&self.apps, &self.modules, &self.containers, &self.tasks]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }
}

/// Reads `dir`; `declared` is what the modules this machine knows are recognised by.
pub fn detect(dir: &Path, declared: &[Declared]) -> Detected {
    let found = doze_detect::scan(dir, declared);
    let line = |kind: &str, name: &str, from: &str| Found {
        name: name.to_owned(),
        where_: from.to_owned(),
        becomes: format!("{kind} {name:?}"),
    };
    let module = |m: &doze_detect::Module| line(&format!("module {}", m.module), &m.name, &m.why);
    Detected {
        apps: found
            .apps
            .iter()
            .map(|a| line("app", &a.name, &a.run))
            .collect(),
        modules: found.modules.iter().map(module).collect(),
        containers: found
            .containers
            .iter()
            .map(|c| line("container", &c.name, &c.why))
            .collect(),
        tasks: found
            .tasks
            .iter()
            .map(|t| line("task", &t.name, &t.run))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::detect;
    use doze_detect::{Declared, scaffold, scan};
    use doze_module_proto::msg::hints::Detect;
    use std::path::Path;

    /// A module for Postgres, which a container stands for, and one nothing else does.
    fn declared() -> Vec<Declared> {
        let one = |module: &str, label: &str, image: &str| Declared {
            module: module.into(),
            label: label.into(),
            detect: Detect {
                images: vec![image.into()],
                ..Detect::default()
            },
            ..Declared::default()
        };
        vec![
            one("postgres", "db", "postgres"),
            one("kafka", "events", "apache/kafka"),
        ]
    }

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
    }

    /// The table names the blocks `doze init` writes, one for one.
    #[test]
    fn the_table_is_what_init_writes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        write(
            p,
            "package.json",
            r#"{"name":"shopfront","scripts":{"dev":"vite"},"dependencies":{"ioredis":"5"}}"#,
        );
        write(p, "pnpm-lock.yaml", "");
        write(
            p,
            "docker-compose.yml",
            "services:\n  store:\n    image: postgres:17\n  mq:\n    image: apache/kafka:4\n",
        );
        write(p, "Makefile", "migrate:\n\tgo run ./migrate\nbuild:\n");
        let d = detect(p, &declared());
        assert_eq!(d.counts(), ["1 app", "1 module", "2 containers", "1 task"]);
        let lines: Vec<(String, String, String)> = d
            .items()
            .into_iter()
            .map(|f| (f.name, f.where_, f.becomes))
            .collect();
        let want = [
            ("shopfront", "pnpm run dev", "app \"shopfront\""),
            (
                "events",
                "docker-compose.yml has a apache/kafka service",
                "module kafka \"events\"",
            ),
            (
                "store",
                "docker-compose.yml has a postgres service",
                "container \"store\"",
            ),
            (
                "cache",
                "package.json depends on ioredis",
                "container \"cache\"",
            ),
            ("migrate", "make migrate", "task \"migrate\""),
        ];
        assert_eq!(
            lines,
            want.map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()))
        );
        let written = scaffold(&scan(p, &declared()));
        for (_, _, block) in lines {
            assert!(
                written.contains(&format!("\n{block} {{")),
                "{block}\n{written}"
            );
        }
    }

    #[test]
    fn a_folder_that_is_not_there_has_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            detect(&dir.path().join("nope"), &declared())
                .items()
                .is_empty()
        );
    }
}
