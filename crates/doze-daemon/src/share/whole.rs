//! All of a shared container's data deleted, every project's: the one act on it that no project asks for alone.
//!
//! Not built yet, and refused. A container's volumes are deleted by the machinery of `doze reset` for containers, which
//! is on a branch of its own; [`reset_all`] is the one place it goes into, with `Parts::data_is_new` told once the volumes
//! are gone, so every part is made again at the container's next start.

use crate::Daemon;
use crate::unary::failed;
use doze_control::Response;

/// The `reset` op on the shared container `key`.
pub(crate) async fn reset_all(d: &Daemon, key: &str) -> Response {
    let image = match &d.inner.parts {
        Some(parts) => parts.listed(key).await.map(|l| l.image),
        None => Err("this daemon shares nothing".into()),
    };
    match image {
        Ok(image) => failed(
            &format!("this doze cannot delete all the data of the shared {image} yet"),
            "",
        ),
        Err(why) => failed(&why, doze_control::fault::NOT_FOUND),
    }
}
