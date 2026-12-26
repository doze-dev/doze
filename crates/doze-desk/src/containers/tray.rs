//! The containers in the menu bar: one line that counts those outside every stack and opens the app on them. A stack's
//! own containers are the stack's line.

use doze_containers_view::{home, list};

use super::state::EngineState;

/// How many containers outside every stack there are, and how many of them run.
#[must_use]
pub fn outside(e: &EngineState) -> (usize, usize) {
    let out = || e.containers.iter().filter(|c| home::outside(c));
    (out().count(), list::awake(out()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::containers::fixtures::day;

    #[test]
    fn it_counts_the_containers_outside_every_stack() {
        let day = day();
        let (all, running) = outside(&day);
        assert!(all < day.containers.len(), "a stack's own are left out");
        assert_eq!((all, running), (4, 3));
        assert_eq!(outside(&EngineState::default()), (0, 0));
    }
}
