//! The container engine the host hands a module that asks for one (`Server::containers`, protocol minor 4).
//!
//! ```ignore
//! let engine = cx.containers();                   // Option<&ContainerEngine>
//! let label = (containers::OWNER_LABEL, engine.owner.as_str());
//! ```

use doze_module_proto::msg::instance::Instance;
pub use doze_module_proto::msg::instance::{Address, ContainerEngine, DOCKER_API, OWNER_LABEL};

/// `instance`'s engine when the host gave one that speaks the Docker Engine API; `None` otherwise (an older host, no
/// engine, or an API this build does not know).
#[must_use]
pub fn docker(instance: &Instance) -> Option<&ContainerEngine> {
    instance.containers.as_ref().filter(|e| e.api == DOCKER_API)
}

/// The engine's socket as a `DOCKER_HOST` value: `unix:///path` or `tcp://host:port`.
#[must_use]
pub fn docker_host(engine: &ContainerEngine) -> String {
    match &engine.socket {
        Address::Unix(p) => format!("unix://{p}"),
        Address::Tcp(a) => format!("tcp://{a}"),
    }
}

/// The label pair each container the instance starts carries, so the host stops and removes only its own.
#[must_use]
pub fn owner_label(engine: &ContainerEngine) -> (&'static str, &str) {
    (OWNER_LABEL, engine.owner.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_module_proto::msg::value::{Node, Value};

    fn instance(containers: Option<ContainerEngine>) -> Instance {
        Instance {
            name: "aws".into(),
            engine: "aws".into(),
            version: String::new(),
            data_dir: String::new(),
            socket_dir: String::new(),
            spec: Node::bare(Value::Map(Default::default())),
            host: String::new(),
            listeners: Default::default(),
            deps: vec![],
            toolchain: None,
            dir: String::new(),
            containers,
        }
    }

    fn engine(api: &str) -> ContainerEngine {
        ContainerEngine {
            socket: Address::Unix("/run/docker.sock".into()),
            api: api.into(),
            host_name: "aws.shop.doze".into(),
            owner: "aws/aws.shop".into(),
        }
    }

    #[test]
    fn only_a_docker_engine_is_given_to_the_module() {
        assert_eq!(docker(&instance(None)), None);
        let i = instance(Some(engine("docker")));
        let e = docker(&i).map(|e| (docker_host(e), owner_label(e)));
        assert_eq!(
            e,
            Some((
                "unix:///run/docker.sock".to_string(),
                ("dev.doze.owner", "aws/aws.shop")
            ))
        );
        assert_eq!(docker(&instance(Some(engine("containerd")))), None);
        let tcp = ContainerEngine {
            socket: Address::Tcp("127.0.0.1:2375".into()),
            ..engine("docker")
        };
        assert_eq!(docker_host(&tcp), "tcp://127.0.0.1:2375");
    }
}
