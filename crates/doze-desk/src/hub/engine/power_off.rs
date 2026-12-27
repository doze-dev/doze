//! The containers engine, before the machine powers off.

use doze_containers_client::control::{Answer, Op};
use doze_containers_view::{Container, container, verbs};

use crate::Hub;

impl Hub {
    /// Whether the engine's daemon runs. Asking starts none.
    pub(crate) fn engine_runs(&self) -> bool {
        self.engine_socket()
            .is_ok_and(doze_containers_client::daemon_runs)
    }

    /// Puts the engine to sleep: its virtual machine powers off, and the last thing it does is to write to the disk what
    /// containers wrote and nobody flushed. Stopping containers alone does not do that.
    ///
    /// A container that no stack owns sleeps first, with the time it has to stop: the next connection wakes it, as after
    /// any restart of the machine. `engine.stop` with `force` would stop it for good. While something runs all the same (a
    /// stack that is late) the engine refuses, and is left as it is. Blocks until it is over; starts no engine.
    pub(crate) fn engine_power_off(&self) {
        if !self.engine_runs() {
            return;
        }
        let Ok(Answer::Containers(all)) = self.engine_answer(Op::ContainerList) else {
            return;
        };
        let all = all.into_iter().map(Container::from);
        let own: Vec<Container> = all
            .filter(|c| container::is_awake(c) && verbs::stack_of(c).is_none())
            .collect();
        std::thread::scope(|all| {
            for c in own {
                all.spawn(move || {
                    let _ = self.engine_answer(Op::ContainerSleep {
                        container: c.name.clone(),
                        if_unused: false,
                    });
                });
            }
        });
        let _ = self.engine_answer(Op::EngineStop {
            force: false,
            exit: false,
        });
    }
}
