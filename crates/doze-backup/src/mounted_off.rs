//! Where the containers engine's client does not build: there are no volumes to copy.

use crate::{Engine, Stop};
use std::collections::BTreeMap;
use std::io::{self, Read};

const NONE: &str = "there is no containers engine on this system";

#[derive(Debug)]
pub(crate) struct Mounted;

impl Mounted {
    pub(crate) fn of(_: &Engine, _: &str, _: &[(&str, &str)], _: Stop<'_>) -> io::Result<Mounted> {
        Err(io::Error::other(NONE))
    }

    pub(crate) fn read(&self, _: &str, _: Stop<'_>) -> io::Result<io::Empty> {
        Err(io::Error::other(NONE))
    }

    pub(crate) fn write(&mut self, _: &mut dyn Read, _: Stop<'_>) -> io::Result<()> {
        Err(io::Error::other(NONE))
    }

    pub(crate) fn close(self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) type Run = Option<()>;

pub(crate) fn asleep(_: &Engine, _: &str) -> io::Result<Run> {
    Err(io::Error::other(NONE))
}

pub(crate) fn emptied(
    _: &Engine,
    _: (&str, &str),
    _: Option<&BTreeMap<String, String>>,
) -> io::Result<()> {
    Err(io::Error::other(NONE))
}
