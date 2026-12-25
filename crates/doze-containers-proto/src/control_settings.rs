//! The engine's settings a person changes: how big its VM may get, the proxy its downloads go through, the
//! registries it treats specially, and the addresses its networks use. The engine keeps them (one owner) and says
//! them whole in [`SettingsView`]; a change names only what changes ([`Configure`]).

use serde::{Deserialize, Serialize};

/// What `engine.configure` changes. A field that is absent stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Configure {
    /// The most memory all containers together may use, in MiB; 0: the engine decides from the machine's memory.
    /// In force from the VM's next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// The most CPUs the containers may use; 0: the engine decides. In force from the VM's next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// The proxy. In force for the next download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Proxy>,
    /// The mirrors of Docker Hub, tried in order before it, as URLs (`https://mirror.example.com`). The whole
    /// list: empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirrors: Option<Vec<String>>,
    /// The registries reached without a certificate that checks out, or over plain http, as `host[:port]`. The
    /// whole list: empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insecure: Option<Vec<String>>,
    /// The private range new networks take their addresses from, as a CIDR (`10.200.0.0/16`), wide enough for
    /// sixteen networks (a /20 or wider); empty: the engine's own. Networks that exist keep theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address_pool: Option<String>,
}

/// Where downloads go through.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// What the system is set to (and the daemon's own `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`).
    #[default]
    System,
    /// The addresses given here.
    Manual,
    /// None, whatever the system says.
    Off,
}

/// The proxy setting. Its `Debug` never prints the login a proxy's address may carry.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proxy {
    /// Which.
    #[serde(default)]
    pub mode: ProxyMode,
    /// For plain http, as a URL (`http://proxy.example.com:3128`). Read with [`ProxyMode::Manual`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// For https. Absent: the one for http.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub https: Option<String>,
    /// Hosts, domains (`.example.com`) and ranges reached directly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_proxy: Vec<String>,
    /// Whether new containers are given the proxy in force as `HTTP_PROXY`, `HTTPS_PROXY` and `NO_PROXY` (and the
    /// lowercase three), unless they set their own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub containers: bool,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy")
            .field("mode", &self.mode)
            .field("http", &self.http.as_deref().map(without_login))
            .field("https", &self.https.as_deref().map(without_login))
            .field("no_proxy", &self.no_proxy)
            .field("containers", &self.containers)
            .finish()
    }
}

/// A proxy's address with the user and password in front of its host left out
/// (`http://user:secret@proxy:3128` reads `http://[login]@proxy:3128`). Text that is not an address with a host
/// is not printed at all: what is in it cannot be told from a password.
fn without_login(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return if url.contains('@') {
            "[not shown]".to_owned()
        } else {
            url.to_owned()
        };
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    match authority.rsplit_once('@') {
        Some((_, host)) => format!("{scheme}://[login]@{host}{after}"),
        None => url.to_owned(),
    }
}

impl std::fmt::Debug for SettingsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Named one by one, so a field added later does not compile until it is decided here.
        let SettingsView {
            memory_mb,
            memory_auto_mb,
            memory_now_mb,
            memory_host_mb,
            cpus,
            cpus_auto,
            cpus_host,
            cpus_now,
            restart,
            sized,
            proxy,
            proxy_now,
            mirrors,
            insecure,
            address_pool,
            address_pool_default,
            overlaps,
        } = self;
        f.debug_struct("SettingsView")
            .field("memory_mb", memory_mb)
            .field("memory_auto_mb", memory_auto_mb)
            .field("memory_now_mb", memory_now_mb)
            .field("memory_host_mb", memory_host_mb)
            .field("cpus", cpus)
            .field("cpus_auto", cpus_auto)
            .field("cpus_host", cpus_host)
            .field("cpus_now", cpus_now)
            .field("restart", restart)
            .field("sized", sized)
            .field("proxy", proxy)
            .field("proxy_now", &proxy_now.as_deref().map(without_login))
            .field(
                "mirrors",
                &mirrors.iter().map(|m| without_login(m)).collect::<Vec<_>>(),
            )
            .field("insecure", insecure)
            .field("address_pool", address_pool)
            .field("address_pool_default", address_pool_default)
            .field("overlaps", overlaps)
            .finish()
    }
}

/// A range of the machine's own that the engine's address range, or a network made before, overlaps: traffic to one of the two goes astray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlap {
    /// The machine's range (`10.200.4.0/24`).
    pub subnet: String,
    /// Whose it is, as the system names it (`utun4`, `en0`).
    pub interface: String,
}

/// Every setting, as kept and as in force. Answered by `engine.settings` and `engine.configure`. Its `Debug`
/// never prints the login an address in it may carry (the proxy's, the proxy in force, a mirror's).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsView {
    /// The memory ceiling the person set, in MiB. Absent: the engine decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// The ceiling the engine decides for this machine.
    pub memory_auto_mb: u32,
    /// The ceiling of the VM that is up. Absent while none is (and on a Linux host, where there is no VM: the
    /// machine's memory is the containers').
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_now_mb: Option<u32>,
    /// The machine's memory.
    pub memory_host_mb: u32,
    /// The CPUs the person set. Absent: the engine decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// The CPUs the engine decides for this machine. Absent from an engine that gives every core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus_auto: Option<u32>,
    /// The machine's cores.
    pub cpus_host: u32,
    /// The CPUs of the VM that is up. Absent while none is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus_now: Option<u32>,
    /// Whether the VM is up with a size other than the one kept: the new one is in force once it has slept and
    /// woken (`doze containers sleep`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
    /// Whether the sizes can be set at all: false on a Linux host.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sized: bool,
    /// The proxy as kept.
    #[serde(default)]
    pub proxy: Proxy,
    /// The proxy in force for https downloads now, as a URL: what [`ProxyMode::System`] found, or the manual one.
    /// Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_now: Option<String>,
    /// The mirrors of Docker Hub, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirrors: Vec<String>,
    /// The registries reached without a certificate that checks out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub insecure: Vec<String>,
    /// The range new networks take their addresses from, as a CIDR.
    pub address_pool: String,
    /// The engine's own range, which an empty setting goes back to.
    pub address_pool_default: String,
    /// The machine's ranges that the range in use or an existing network overlaps, as last looked (when this view was made).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlaps: Vec<Overlap>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxys_login_is_not_in_what_debug_prints() {
        let p = Proxy {
            mode: ProxyMode::Manual,
            http: Some("http://ada:hunter2@proxy.example.com:3128".into()),
            https: Some("ada:hunter2@proxy.example.com:3129".into()),
            no_proxy: vec![".example.com".into()],
            containers: true,
        };
        let said = format!("{p:?}");
        assert!(!said.contains("hunter2") && !said.contains("ada"), "{said}");
        assert!(
            said.contains("http://[login]@proxy.example.com:3128"),
            "{said}"
        );
        // An address with no login reads as it is.
        let plain = Proxy {
            http: Some("http://proxy.example.com:3128/x".into()),
            ..Proxy::default()
        };
        assert!(format!("{plain:?}").contains("http://proxy.example.com:3128/x"));
        // What goes over the wire is unchanged.
        let json = serde_json::to_string(&p).unwrap_or_default();
        assert!(
            json.contains("ada:hunter2@proxy.example.com:3128"),
            "{json}"
        );
    }

    #[test]
    fn no_login_is_in_what_debug_prints_of_every_setting() {
        let v = SettingsView {
            proxy: Proxy {
                mode: ProxyMode::Manual,
                http: Some("http://ada:hunter2@proxy.example.com:3128".into()),
                ..Proxy::default()
            },
            proxy_now: Some("http://ada:hunter2@proxy.example.com:3128".into()),
            mirrors: vec!["https://ada:hunter2@mirror.example.com".into()],
            ..SettingsView::default()
        };
        let said = format!("{v:?}");
        assert!(!said.contains("hunter2") && !said.contains("ada"), "{said}");
        assert!(
            said.contains("proxy_now: Some(\"http://[login]@proxy.example.com:3128\")"),
            "{said}"
        );
        assert!(
            said.contains("https://[login]@mirror.example.com"),
            "{said}"
        );
    }
}
