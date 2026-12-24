//! A throwaway doze home with a shared stack in it, and a project beside it.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use crate::support::{Fixtures, OracleHost};
use doze_config::{Config, Error, Options, Shares, load, load_shape};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct World(PathBuf);

impl World {
    pub fn new() -> World {
        static WORLDS: AtomicUsize = AtomicUsize::new(0);
        let n = WORLDS.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "doze-config-shared-{}-{n}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let w = World(root);
        std::fs::create_dir_all(w.project()).unwrap();
        std::fs::create_dir_all(w.shared()).unwrap();
        w
    }

    pub fn project(&self) -> PathBuf {
        self.0.join("market")
    }

    pub fn shared(&self) -> PathBuf {
        self.0.join("home").join(".doze").join("shared")
    }

    /// The shared stack's file, as the messages name it.
    pub fn shared_file(&self) -> String {
        self.shared().join("doze.hcl").display().to_string()
    }

    /// The shared stack's doze.hcl says `hcl`.
    pub fn with_shared(self, hcl: &str) -> World {
        std::fs::write(self.shared_file(), hcl).unwrap();
        self
    }

    /// The project's doze.hcl, loaded.
    pub fn load(&self, hcl: &str, shares: &dyn Shares) -> Result<Config, Error> {
        self.read(self.project(), hcl, shares, false)
    }

    /// The project's doze.hcl, its shape alone.
    pub fn shape(&self, hcl: &str, shares: &dyn Shares) -> Result<Config, Error> {
        self.read(self.project(), hcl, shares, true)
    }

    /// The shared stack's own doze.hcl, loaded.
    pub fn load_shared(&self, hcl: &str) -> Result<Config, Error> {
        self.read(self.shared(), hcl, &doze_config::NoShares, false)
    }

    fn read(
        &self,
        dir: PathBuf,
        hcl: &str,
        shares: &dyn Shares,
        shape: bool,
    ) -> Result<Config, Error> {
        std::fs::write(dir.join("doze.hcl"), hcl).unwrap();
        let host = OracleHost {
            home: self.0.join("home"),
            cwd: dir,
            zone: None,
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: BTreeMap::new(),
            version: "dev".into(),
            shares,
        };
        if shape {
            load_shape("doze.hcl", &opts)
        } else {
            load("doze.hcl", &opts)
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The first diagnostic: `line:column | summary | detail`.
pub fn said(e: &Error) -> String {
    e.diags.iter().next().map_or_else(
        || e.text.clone(),
        |d| {
            let at = d.subject.unwrap_or_default().start;
            format!("{}:{} | {} | {}", at.line, at.column, d.summary, d.detail)
        },
    )
}
