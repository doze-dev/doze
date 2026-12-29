//! The image of a block. The engine has one image by a name, and which platform that is for is the last pull's, which may
//! have been another block's. So a block has its image only when the one there is for the platform that it says.
//!
//! One that says none wants the image for this machine: is the one there for another platform, it is pulled again. When none
//! can be had (the registry has it for other platforms, or is not reached) it takes what is there, and so it does with an
//! image that did not come by a pull: somebody built it here, or loaded it, as it is. A container that is made already
//! stays.

use super::engine::said;
use super::request::Want;
use doze_containers_client::Client;
use doze_containers_proto::control::{Answer, ContainerView, ImageView, Op, Platform};
use doze_containers_proto::{ErrorCode, Fault};
use doze_containers_view::platform::instead;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the engine has by the name of a block's image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum There {
    Its,
    /// One for another platform, and the block says none.
    Another,
    Nothing,
}

/// Set once there was no image for this machine to be had, for a block that says no platform: one for another does.
#[derive(Debug, Default)]
pub struct AnyDoes(AtomicBool);

impl AnyDoes {
    pub(super) fn is(&self, so: bool) {
        self.0.store(so, Ordering::SeqCst);
    }

    fn get(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

fn all(c: &mut Client) -> Result<Vec<ImageView>, String> {
    match c.call(Op::ImageList) {
        Ok(Answer::Images(all)) => Ok(all),
        Ok(_) => Err("the engine answered image.list with something else".into()),
        Err(f) => Err(said("listing images", &f)),
    }
}

/// What the engine has by the name of `want`'s image, compared as Docker does (`alpine` is `docker.io/library/alpine:latest`).
pub(super) fn there(c: &mut Client, want: &Want, any: &AnyDoes) -> Result<There, String> {
    let named: Option<doze_oci::Reference> = want.image.parse().ok();
    let is = |r: &String| {
        *r == want.image || (named.is_some() && r.parse::<doze_oci::Reference>().ok() == named)
    };
    let all = all(c)?;
    let its: Vec<&ImageView> = all.iter().filter(|i| i.references.iter().any(is)).collect();
    Ok(if its.iter().any(|i| does(want, i, any)) {
        There::Its
    } else if its.is_empty() || want.request.platform.is_some() {
        There::Nothing
    } else {
        There::Another
    })
}

/// Whether `want` runs on the image `i`.
fn does(want: &Want, i: &ImageView, any: &AnyDoes) -> bool {
    match &want.request.platform {
        Some(_) => fits(want, &i.platform),
        None => any.get() || i.origin.is_some() || is_this_machines(&i.platform),
    }
}

/// Whether an image for `platform` is one for this machine, which is what a pull that says no platform asks for.
pub(super) fn is_this_machines(platform: &Platform) -> bool {
    // It may be, and the registry has no other: the engine asks no more of it for a block that says none.
    platform.arch.is_empty() || is_for(&Platform::host_linux(), platform)
}

/// Whether the container `v` was made from an image that `want` runs on: the name may have been another one's then.
/// An image that is gone says nothing against it.
pub(super) fn made_right(
    c: &mut Client,
    want: &Want,
    v: &ContainerView,
    any: &AnyDoes,
) -> Result<bool, String> {
    let all = all(c)?;
    let its = all.iter().find(|i| i.digest == v.image_digest);
    Ok(its.is_none_or(|i| does(want, i, any)))
}

/// Whether an image for `platform` is one for `want`.
pub(super) fn fits(want: &Want, platform: &Platform) -> bool {
    let asked = want.request.platform.as_ref();
    asked.is_none_or(|p| is_for(p, platform))
}

/// Whether an image for `platform` runs as `asked`, by the engine's rule (`doze-runspec`'s `check_platform`), which refuses
/// the container otherwise: one whose config names no system (made by hand, or by an old builder) is one for any. One that
/// names its system and no architecture is not.
fn is_for(asked: &Platform, platform: &Platform) -> bool {
    platform.os.is_empty() || asked.accepts(platform)
}

/// Why the image that came for `want` is not used: a registry that has it for one platform alone sends that one.
pub(super) fn another(want: &Want, platform: &Platform) -> String {
    let asked = want.request.platform.as_ref();
    let asked = asked.map(ToString::to_string).unwrap_or_default();
    let why = format!("no image for {asked}; there are images for {platform}");
    refused(&want.image, &Fault::new(ErrorCode::Registry, why))
}

/// Why `image` was not pulled, and on a line of its own what to do about it: what to write in the block when the image is
/// there for other platforms only, else the engine's hint.
pub(super) fn refused(image: &str, f: &Fault) -> String {
    let fix = match instead(&f.message) {
        Some(p) => Some(format!(
            "to run that one, write platform = \"{p}\" in the container's block"
        )),
        None => f.hint.clone().filter(|h| !h.is_empty()),
    };
    let why = format!("pulling {image}: {}", f.message);
    match fix {
        Some(fix) => format!("{why}\nfix: {fix}"),
        None => why,
    }
}
