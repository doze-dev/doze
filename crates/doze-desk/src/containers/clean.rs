//! The Images page's clean-up (storyboard app-08): the card a dry run priced, its button while the engine removes
//! what it priced, and what is said once it answered. The engine removes images on the host: the VM is never woken
//! for it, asleep or awake, so the card offers no Wake. Every word is `doze-containers-view`'s.

use doze_containers_client::control::DiskReclaimView;
use doze_containers_view::shelf;

/// The clean-up card under the images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanCard {
    /// `would remove 2 images used by nothing, 338 MB. Every volume is kept.`
    pub sentence: String,
    /// `Remove 2 images`, or `Removing…` while the engine works.
    pub label: String,
    /// The engine is removing them: a second click asks nothing.
    pub busy: bool,
}

/// The card, from the last dry run and whether a clean-up is in flight; none when a clean-up would take nothing
/// (the card goes once the images are read again after one).
#[must_use]
pub fn card(dry_run: Option<&DiskReclaimView>, busy: bool) -> Option<CleanCard> {
    let (sentence, label) = shelf::clean_up(dry_run?)?;
    Some(CleanCard {
        sentence,
        label: if busy {
            shelf::CLEANING.to_owned()
        } else {
            label
        },
        busy,
    })
}

/// What is said at the foot once the engine answered: `Removed 2 images, 338 MB`, or why nothing was.
#[must_use]
pub fn said(answer: &Result<DiskReclaimView, String>) -> String {
    match answer {
        Ok(went) => shelf::cleaned(went),
        Err(why) => shelf::clean_failed(why),
    }
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;
