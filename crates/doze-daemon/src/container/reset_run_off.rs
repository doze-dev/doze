//! Where the containers engine's client does not build (Windows): no container ever ran, so a reset has none to
//! delete.

use super::ContainerPlanner;
use super::reset::{Found, NotReset};
use crate::reset_note::Owed;

impl ContainerPlanner {
    /// Nothing of a container's is here.
    pub(crate) fn reset_plan(&self, _owed: &Owed, _shared: bool) -> Result<Found, String> {
        Ok(Found {
            empty: true,
            ..Found::default()
        })
    }

    /// No volume is known here.
    pub(crate) fn agreed_to(&self, names: &[String]) {
        names.clone_into(&mut crate::lock(&self.agreed));
    }

    /// Nor under another name.
    pub(crate) fn reset_old_name(&self, _owed: &Owed) -> Result<Found, NotReset> {
        Ok(Found::default())
    }

    /// Nothing to delete; the record is written all the same, for the folders that go after it.
    pub(crate) fn reset(
        &self,
        owed: &Owed,
        _shared: bool,
        begin: &mut dyn FnMut(&Found) -> Result<(), String>,
    ) -> Result<Found, NotReset> {
        let found = Found {
            owed: Owed {
                empty: true,
                ..owed.clone()
            },
            empty: true,
            ..Found::default()
        };
        begin(&found).map_err(NotReset::before)?;
        Ok(found)
    }
}
