//! Where the containers engine's client does not build (Windows): no container ever ran, so a reset has none to
//! delete.

use super::ContainerPlanner;
use super::reset::{Found, NotReset, Owed};

impl ContainerPlanner {
    /// Nothing of a container's is here.
    pub(crate) fn reset_plan(&self, _owed: &Owed) -> Result<Found, String> {
        Ok(Found::default())
    }

    /// Nothing to delete; the note is written all the same, for the folders that go after it.
    pub(crate) fn reset(
        &self,
        owed: &Owed,
        begin: &mut dyn FnMut(&Owed) -> Result<(), String>,
    ) -> Result<Found, NotReset> {
        begin(owed).map_err(NotReset::before)?;
        Ok(Found::default())
    }
}
