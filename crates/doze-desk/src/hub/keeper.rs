//! The shared containers while no daemon runs them, and how that daemon is had for an act. Both are doze-daemon's, which
//! this crate does not link: the app hands them in as a [`Keeper`].

use super::{Hub, Inner};
use crate::events::Journal;
use crate::stack::lock;
use crate::view::StackView;
use doze_control::shared::{Stands, silence};
use doze_control::{Connection, Error, InstanceView};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

/// What is asked of the daemon, once more when that daemon ended before it did it.
pub type Asked<'a> = &'a mut dyn FnMut(&Connection) -> Result<(), doze_control::Error>;

/// The record of the shared containers, and their daemon.
pub trait Keeper: fmt::Debug + Send + Sync {
    /// Which there are, read from the disk: nothing is started, woken or written. `None`: a daemon runs or starts, and is
    /// to be asked instead. An error is a sentence: the record cannot be read.
    fn recorded(&self, home: &Path) -> Option<Result<Recorded, String>>;

    /// Asks their daemon, found or started. It blocks, for minutes at worst. `twice`: what is asked may be done two times
    /// over.
    ///
    /// # Errors
    /// What `ask` returned, or why there is no daemon to ask.
    fn ask(&self, home: &Path, twice: bool, ask: Asked<'_>) -> Result<(), doze_control::Error>;
}

/// The shared containers as the record has them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recorded {
    pub instances: Vec<InstanceView>,
    /// Their last daemon did not get to stop: what each does now is not known.
    pub crashed: bool,
    /// What their last daemon wrote of them.
    pub events: Arc<Journal>,
}

impl Inner {
    /// The record as a view of doze's own daemon that does not run; `None` while there is none, or it cannot be read.
    pub(super) fn owner_on_record(&self) -> Option<StackView> {
        let read = self.recorded.as_ref()?.as_ref().ok()?;
        let mut v = StackView::new(self.owner_key.clone()?);
        doze_projects::shared::NAME.clone_into(&mut v.name);
        v.instances = Arc::new(read.instances.clone());
        v.events = Arc::clone(&read.events);
        Some(v)
    }

    /// Who says what a stack's shared containers do: their daemon while it answers, else the record; and how it stands.
    pub(super) fn owner_for_stacks(&self) -> (Option<StackView>, Stands) {
        let followed = self.owner_key.as_ref().and_then(|k| self.stacks.get(k));
        let owner = self.owner();
        let stands = match (&self.recorded, &owner) {
            (_, Some(o)) if o.link.is_live() => Stands::Answers,
            (_, Some(o)) if followed.is_some() && Error::says_silence(&o.link.error) => {
                let pid = self.owner_key.as_ref().and_then(doze_projects::daemon_pid);
                let pid = pid.filter(|p| p.alive).map(|p| p.pid);
                Stands::Silent(silence(pid, "it said nothing for some seconds"))
            }
            // One that is gone, and the record not read since, is on its way: nobody knows yet how it ended.
            _ if followed.is_some() => Stands::Away,
            (Some(Ok(r)), _) if r.crashed => Stands::Crashed,
            (Some(Ok(_)), _) => Stands::Stopped,
            (Some(Err(why)), _) => Stands::Unread(why.clone()),
            (None, _) => Stands::Away,
        };
        (owner, stands)
    }
}

impl Hub {
    /// Reads the record when no daemon runs them. Not while hidden: nobody looks, and it is read again as soon as somebody
    /// does. Whether it changed.
    pub(super) fn read_record(&self, runs: bool) -> bool {
        let Some(keeper) = &self.shared.o.keeper else {
            return false;
        };
        {
            let inner = lock(&self.shared.inner);
            if inner.hidden && inner.refreshed && !runs {
                return false;
            }
        }
        let read = if runs {
            None
        } else {
            keeper.recorded(&self.shared.o.home)
        };
        let mut inner = lock(&self.shared.inner);
        let moved = inner.recorded != read;
        inner.recorded = read;
        moved
    }

    /// Why the record of the shared containers cannot be read, when it cannot.
    #[must_use]
    pub fn shared_unread(&self) -> Option<String> {
        match &lock(&self.shared.inner).recorded {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        }
    }
}
