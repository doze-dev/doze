//! What the daemon answers to `judge` (`Response::result`), of a container in its first start.

/// Its block makes another container by now, or it is in no first start: nothing was asked.
pub const ANOTHER: &str = "another";
/// Its new check passes, and its port listens: its first start is finished, and noted so.
pub const FINISHED: &str = "finished";
/// Not yet, and `Response::lines` says why. It can be asked again.
pub const NOT_YET: &str = "not_yet";
