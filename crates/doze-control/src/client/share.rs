//! The `share.` ops as typed calls: what a project asks the daemon of the shared containers.

use super::connection::Connection;
use super::ops::OTHER_DOZE;
use crate::{Error, Op, Request, Response, ShareAsk, ShareDiffers, ShareProject, ShareView, fault};

/// What `share.join` and `share.ready` come back with when nothing failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareAnswer {
    /// It is this project's to use: `address` and `data`.
    Given(ShareView),
    /// Others use it with other settings; the daemon's sentence says so too.
    Differs(ShareDiffers, String),
}

impl ShareAnswer {
    /// What the response `r` to `op` means. `differs` is an answer, any other refusal an error.
    ///
    /// # Errors
    /// The refusal, or a yes that says nothing.
    pub fn of(op: Op, r: Response) -> Result<ShareAnswer, Error> {
        let r = allowed(op, r)?;
        match (r.code == fault::DIFFERS, r.share) {
            (true, share) => Ok(ShareAnswer::Differs(
                share.and_then(|s| s.differs).unwrap_or_default(),
                r.error,
            )),
            (false, Some(share)) => Ok(ShareAnswer::Given(share)),
            (false, None) => Err(Error::NoResponse(op.as_str().to_owned())),
        }
    }
}

impl Connection {
    /// Asks for a shared container by name and settings (`share.join`, or `share.ready`, which waits for it).
    pub fn share_ask(&self, op: Op, ask: ShareAsk) -> Result<ShareAnswer, Error> {
        ShareAnswer::of(op, self.share_op(op, ask)?)
    }

    /// Says every shared container the project's doze.hcl has now (`share.keep`): it uses no other any more.
    pub fn share_keep(&self, project: ShareProject, names: Vec<String>) -> Result<(), Error> {
        let ask = ShareAsk {
            project,
            names,
            ..ShareAsk::default()
        };
        self.share_op(Op::ShareKeep, ask).map(drop)
    }

    /// Says that the project's apps and tasks that use `name` are stopped, for its new `data` (`share.quiet`).
    pub fn share_quiet(&self, project: ShareProject, name: &str, data: &str) -> Result<(), Error> {
        let ask = ShareAsk {
            project,
            name: name.to_owned(),
            data: data.to_owned(),
            ..ShareAsk::default()
        };
        self.share_op(Op::ShareQuiet, ask).map(drop)
    }

    fn share_op(&self, op: Op, ask: ShareAsk) -> Result<Response, Error> {
        // A change fetches its image first, however long that takes. Given up here, it would be made all the same.
        let limit = if ask.change { None } else { self.timeout() };
        let r = self.send(Request::share(op, ask))?.answer(limit)?;
        allowed(op, r)
    }
}

/// The answer to a `share.` op: `differs` is one, any other refusal is an error.
fn allowed(op: Op, r: Response) -> Result<Response, Error> {
    if r.error.is_empty() || r.code == fault::DIFFERS {
        return Ok(r);
    }
    let message = if r.error == format!("unknown op: {}", op.as_str()) {
        OTHER_DOZE.to_owned()
    } else {
        r.error
    };
    Err(Error::Daemon {
        message,
        code: r.code,
    })
}
