//! Where an instance is reached, made once. The daemon fills [`InstanceView::address`] with [`address`] for a running
//! stack, and `doze status` does for a stopped one; every surface prints the field and none splits an endpoint. The
//! rule itself is [`doze_display::addr`], so the words a page draws from an old daemon's view use the same one.

use crate::InstanceView;

pub use doze_display::addr::{address_for as address, port_of};

/// `v`'s address: the one it was sent with, or (a daemon from before the field) the same rule on its endpoint.
#[must_use]
pub fn of(v: &InstanceView) -> String {
    if v.address.is_empty() {
        address(&v.domain, &v.endpoint)
    } else {
        v.address.clone()
    }
}

/// What a row, a pill or a status line shows for `v`: what Open opens when it is web, else where a client connects.
#[must_use]
pub fn shown(v: &InstanceView) -> String {
    if v.open_url.is_empty() {
        of(v)
    } else {
        v.shown(&v.open_url).into_owned()
    }
}
