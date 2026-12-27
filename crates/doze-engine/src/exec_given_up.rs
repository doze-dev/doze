//! A start that is given up halfway (a stop came): what it had started is handed on, to be stopped as a running unit is.
//! Dropped, it would be killed, and it may have had data open from its first moment.

use super::Unit;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, PoisonError};

/// Where such a start leaves what it had started.
#[derive(Debug, Default)]
pub struct GivenUp(Mutex<Option<Unit>>);

impl GivenUp {
    /// What was left here.
    pub fn take(&self) -> Option<Unit> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// The unit of a start that is not over: dropped before [`Starting::ready`], it goes where the start said, or is killed.
#[derive(Debug)]
pub struct Starting<'a> {
    unit: Unit,
    left: Option<&'a GivenUp>,
}

impl<'a> Starting<'a> {
    pub(super) fn new(unit: Unit, left: Option<&'a GivenUp>) -> Starting<'a> {
        Starting { unit, left }
    }

    /// The start is over.
    pub fn ready(mut self) -> Unit {
        std::mem::take(&mut self.unit)
    }
}

impl Deref for Starting<'_> {
    type Target = Unit;

    fn deref(&self) -> &Unit {
        &self.unit
    }
}

impl DerefMut for Starting<'_> {
    fn deref_mut(&mut self) -> &mut Unit {
        &mut self.unit
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        let unit = std::mem::take(&mut self.unit);
        if let Some(to) = self.left.filter(|_| !unit.procs.is_empty()) {
            *to.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(unit);
        }
    }
}
