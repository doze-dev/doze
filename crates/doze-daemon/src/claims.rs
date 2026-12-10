//! Which 127.0.0.1 ports a stack takes (docs/containers/addresses.md): only those its doze.hcl fixes, so which stack
//! starts first decides nothing.

use doze_config::{Instance, Spec};

/// Whether doze.hcl fixes a 127.0.0.1 port for `i`, which doze then also holds for it beside its own address
/// (names on): an app's or a service's `port` (`localhost:3000`, from habit), a container's `host_port`. A
/// container's `port` is its image's own, reached at its name: claiming 127.0.0.1 at it whenever that was free made
/// the stack that started first take a port another stack's process needed (post's mail took market's 8025).
pub(crate) fn fixes_localhost(i: &Instance) -> bool {
    !matches!(&i.spec, Spec::Container(c) if !c.host_port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_port_doze_hcl_fixes_is_also_taken_on_127_0_0_1() {
        let container = |host_port| Instance {
            port: 8025,
            spec: Spec::Container(Box::new(doze_config::model::Container {
                port: 8025,
                host_port,
                ..doze_config::model::Container::default()
            })),
            ..Instance::default()
        };
        assert!(
            !fixes_localhost(&container(false)),
            "a container is reached by its name"
        );
        assert!(
            fixes_localhost(&container(true)),
            "host_port asks for 127.0.0.1"
        );
        let app = Instance {
            port: 2525,
            spec: Spec::Command(Box::default()),
            ..Instance::default()
        };
        assert!(fixes_localhost(&app), "an app's port, from habit");
    }
}
