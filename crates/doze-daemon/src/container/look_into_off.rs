//! Where the containers engine's client does not build (Windows): no container ran here, so no first start of one was cut.

use super::ContainerPlanner;
use super::unfinished::Unfinished;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Eyes {}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)] // WHY: as where a container runs
pub(crate) enum JudgedAgain {
    Another,
    Finished,
    NotYet(String),
}

impl ContainerPlanner {
    #[allow(clippy::unnecessary_wraps)] // WHY: as the one that asks the engine
    pub(crate) fn judged_again(&self, _now: &ContainerPlanner) -> Result<JudgedAgain, String> {
        Ok(JudgedAgain::Another)
    }

    #[allow(clippy::unnecessary_wraps)] // WHY: as the one that writes it down
    pub(super) fn first_begins(&self) -> Result<(), String> {
        Ok(())
    }

    pub(crate) fn unfinished(&self) -> Option<Unfinished> {
        None
    }

    pub(crate) fn sets_up(&self) -> bool {
        false
    }

    /// Nobody can tell.
    pub(super) fn is_a_job(&self) -> bool {
        false
    }

    pub(super) fn is_open_in(
        &self,
        _v: &doze_containers_proto::control::ContainerView,
    ) -> Option<bool> {
        None
    }

    /// Nobody can tell, and its check is all there is.
    pub(super) fn is_over_in(
        &self,
        _v: &doze_containers_proto::control::ContainerView,
        _marks: &[super::unfinished::Mark],
    ) -> bool {
        true
    }

    pub(super) fn with_ports(
        &self,
        v: doze_containers_proto::control::ContainerView,
    ) -> doze_containers_proto::control::ContainerView {
        v
    }

    pub(super) fn looks_at_ports(&self) {}

    #[allow(clippy::unnecessary_wraps)] // WHY: as the one that writes it down
    pub(super) fn opened_since(
        &self,
        _v: &doze_containers_proto::control::ContainerView,
    ) -> Result<(), String> {
        Ok(())
    }

    pub(crate) fn looks_now(&self) {}

    pub(crate) fn is_copied(&self) {}

    pub(crate) fn resumes(&self, _now: bool) {}

    pub(crate) fn why_at_work(&self) -> Option<String> {
        None
    }

    pub(crate) fn first_start_word(&self) -> &'static str {
        ""
    }

    pub(crate) fn first_start_said(&self) -> Option<(&'static str, String)> {
        None
    }

    #[allow(clippy::unnecessary_wraps)] // WHY: as the one that writes it down
    pub(crate) fn use_as_it_is(&self, _starts: bool) -> Result<bool, String> {
        Ok(false)
    }
}
