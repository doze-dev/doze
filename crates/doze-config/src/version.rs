//! doze's own version against the `doze = ">= x.y"` a stack asks for (Go's `dozeversion`). The order and the test of
//! a release are doze's one comparator's (`doze_module_proto::version`), as `doze update` and the app's About use.

pub use doze_module_proto::version::released;

/// This doze (`current`) is older than the stack needs; false unless both are released versions. A beta
/// has what its release has.
pub fn needs_newer(current: &str, need: &str) -> bool {
    doze_module_proto::version::too_old(current, need)
}
