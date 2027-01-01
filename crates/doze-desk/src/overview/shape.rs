//! A stack's shape: what its doze.hcl declares, as `doze --json status` says it in the stack's folder (the CLI's
//! machine contract). Every declared instance: its kind, engine, version, whether it is enabled, the
//! address it is reached at and what Open opens (the daemon's rules), and what the file writes of it (its run line,
//! port, domains, what it needs in the file's order, and the file's own words where it refers to another, for the
//! Grid's tooltips); and, when the file does not load, the loader's words.
//!
//! The loader is the one reader of doze.hcl: the app parses none of it. Before the CLI has answered there is no shape.

use std::collections::BTreeMap;

use serde::Deserialize;

/// The references doze.hcl writes, by the block that writes them, then the block referred to (or `after`):
/// `refs["orders"]["catalog"]` is `CATALOG_URL = app.catalog.url`.
pub type Refs = BTreeMap<String, BTreeMap<String, String>>;

/// One declared instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decl {
    pub name: String,
    /// `app`, `module`, `service`, `task` or `container`.
    pub kind: String,
    /// A module's engine (`postgres`); `process` for an app or a service.
    pub engine: String,
    pub version: String,
    pub enabled: bool,
    /// What it refers to, in the file's order.
    pub needs: Vec<String>,
    pub run: String,
    pub port: Option<u32>,
    pub domains: Vec<String>,
    /// Where the CLI says it listens (`127.0.0.1:5432`), when it said.
    pub endpoint: String,
    /// Where a client will connect once it is up, as the CLI made it with the daemon's rule (`db.shop.doze:5432`).
    pub address: String,
    /// What Open will open once it is up, as the CLI made it (port-less behind a doze front door); empty when no web.
    pub open_url: String,
    /// The file's words where it refers to each name it needs (and `after`).
    pub refs: BTreeMap<String, String>,
    /// The 127.0.0.1 ports its doze.hcl fixes (doze-config's one rule, as the CLI wrote them): the only ports the
    /// checks before Up look at. A container's port reached at its name is not one.
    pub fixed: Vec<u16>,
    /// How it was when `doze status` was asked, and what it said of what is left of it with no daemon: for
    /// [`crate::still_runs`], which asks right after a stop. A page has the state of a stack that runs from its daemon.
    pub state: String,
    pub left: String,
}

/// A stack, as `doze --json status` said it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    pub decls: Vec<Decl>,
    /// The loader's words, when the file does not load.
    pub error: Option<String>,
}

/// `doze status --json` said something this reader could not take.
#[derive(Debug, thiserror::Error)]
#[error("doze status --json: {0}")]
pub struct ShapeError(String);

#[derive(Debug, Default, Deserialize)]
struct Envelope {
    #[serde(default)]
    data: Option<StatusData>,
    #[serde(default)]
    error: Option<EnvelopeError>,
}

#[derive(Debug, Default, Deserialize)]
struct EnvelopeError {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Default, Deserialize)]
struct StatusData {
    #[serde(default)]
    services: Vec<Service>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    name: String,
    #[serde(default)]
    engine: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    group: String,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    open_url: String,
    /// Go's, sorted; `needs` is the file's order.
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default)]
    run: String,
    #[serde(default)]
    port: u32,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    refs: BTreeMap<String, String>,
    #[serde(default)]
    fixed: Vec<FixedPort>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    left: String,
}

#[derive(Debug, Default, Deserialize)]
struct FixedPort {
    #[serde(default)]
    port: u16,
}

fn yes() -> bool {
    true
}

/// What `doze --json status` printed, read: its services, and the loader's words when the file does not load.
pub fn parse_status(json: &str) -> Result<(Vec<Decl>, Option<String>), ShapeError> {
    let env: Envelope = serde_json::from_str(json).map_err(|e| ShapeError(e.to_string()))?;
    let error = env
        .error
        .filter(|e| e.code == "config_invalid" || e.message.contains("Error: "))
        .map(|e| e.message);
    let decls = env
        .data
        .map(|d| d.services)
        .unwrap_or_default()
        .into_iter()
        .map(|s| Decl {
            kind: if s.group.is_empty() {
                "module".into()
            } else {
                s.group
            },
            engine: s.engine,
            version: s.version,
            enabled: s.enabled,
            needs: if s.needs.is_empty() {
                s.depends_on
            } else {
                s.needs
            },
            run: s.run,
            port: (s.port > 0).then_some(s.port),
            domains: s.domains,
            endpoint: s.endpoint,
            address: s.address,
            open_url: s.open_url,
            refs: s.refs,
            fixed: s
                .fixed
                .into_iter()
                .map(|f| f.port)
                .filter(|p| *p > 0)
                .collect(),
            state: s.state,
            left: s.left,
            name: s.name,
        })
        .collect();
    Ok((decls, error))
}

impl Shape {
    /// The shape `doze --json status` printed (`None`: it has not answered, or could not be run).
    pub fn read(status: Option<&str>) -> Shape {
        let (decls, error) = status
            .and_then(|s| parse_status(s).ok())
            .unwrap_or_default();
        Shape { decls, error }
    }

    /// The file's words where each instance refers to another, for the Grid's tooltips.
    pub fn refs(&self) -> Refs {
        self.decls
            .iter()
            .filter(|d| !d.refs.is_empty())
            .map(|d| (d.name.clone(), d.refs.clone()))
            .collect()
    }

    /// The declared instances as a daemon would list them (asleep, nothing running), so a page can draw a stopped
    /// stack the way it will once up: the Map, the rows.
    pub fn instances(&self) -> Vec<doze_control::InstanceView> {
        self.decls.iter().map(super::stopped::view_of).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Shape, parse_status};

    const OFFLINE: &str = r#"{"schema":"doze/v1","command":"doze status","ok":false,"data":{"daemon":{"running":false},"services":[{"name":"api","engine":"process","group":"app","state":"asleep","enabled":true,"conns":0,"memBytes":0,"cpuPercent":0},{"name":"db","engine":"postgres","version":"17","group":"module","state":"asleep","enabled":true,"conns":0,"memBytes":0,"cpuPercent":0}]},"error":{"code":"config_invalid","message":"the stack's config has a mistake —\n\nError: no module called \"postgres\"\n\n  on doze.hcl line 24, in module \"postgres\" \"db\":\n  24: module postgres \"db\" { version = 17 }","exit":5}}"#;

    #[test]
    fn reads_what_the_cli_says() {
        let (decls, error) = parse_status(OFFLINE).unwrap();
        assert_eq!(decls.len(), 2);
        assert_eq!(
            (decls[1].engine.as_str(), decls[1].version.as_str()),
            ("postgres", "17")
        );
        assert!(error.unwrap().contains("Error: no module called"));
        assert!(parse_status("not json").is_err());
    }

    /// The address and the URL are the CLI's, made with the running daemon's rules; nothing here makes one.
    #[test]
    fn the_address_is_the_clis() {
        let json = r#"{"data":{"services":[{"name":"api","group":"app","endpoint":"api.shop.doze","address":"api.shop.doze:8080","openUrl":"http://api.shop.doze"}]}}"#;
        let (d, _) = parse_status(json).unwrap();
        assert_eq!(
            (d[0].address.as_str(), d[0].open_url.as_str()),
            ("api.shop.doze:8080", "http://api.shop.doze")
        );
    }

    /// What the file writes comes from the loader, through the CLI: the run line, the port, the file's order of what
    /// it needs (Go's `dependsOn` is sorted), and its words for the Grid.
    #[test]
    fn what_the_file_writes_is_the_loaders() {
        let json = r#"{"data":{"services":[{"name":"api","group":"app","run":"go run ./cmd/api","port":8080,"dependsOn":["cache","db"],"needs":["db","cache"],"refs":{"db":"DATABASE_URL = module.db.url"}}]}}"#;
        let s = Shape::read(Some(json));
        let api = &s.decls[0];
        assert_eq!(
            (api.run.as_str(), api.port, api.needs.clone()),
            (
                "go run ./cmd/api",
                Some(8080),
                vec!["db".to_owned(), "cache".to_owned()]
            )
        );
        assert_eq!(s.refs()["api"]["db"], "DATABASE_URL = module.db.url");
        assert_eq!(Shape::read(None), Shape::default());
    }
}
