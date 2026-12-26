//! The image of a block. The engine has one image by a name, and which platform that is for is the last pull's: a block
//! that says a platform has its image only when the one there is for it. One that says none takes what is there.

use super::engine::said;
use super::request::Want;
use doze_containers_client::Client;
use doze_containers_proto::control::{Answer, ContainerView, ImageView, Op, Platform};
use doze_containers_view::platform::instead;

fn all(c: &mut Client) -> Result<Vec<ImageView>, String> {
    match c.call(Op::ImageList) {
        Ok(Answer::Images(all)) => Ok(all),
        Ok(_) => Err("the engine answered image.list with something else".into()),
        Err(f) => Err(said("listing images", &f)),
    }
}

/// Whether the engine has the image of `want`, compared as Docker does (`alpine` is `docker.io/library/alpine:latest`).
pub(super) fn is_there(c: &mut Client, want: &Want) -> Result<bool, String> {
    let named: Option<doze_oci::Reference> = want.image.parse().ok();
    let is = |r: &String| {
        *r == want.image || (named.is_some() && r.parse::<doze_oci::Reference>().ok() == named)
    };
    let all = all(c)?;
    let mut its = all.iter().filter(|i| i.references.iter().any(is));
    Ok(its.any(|i| fits(want, &i.platform)))
}

/// Whether the container `v` was made from an image for the platform of `want`: the name may have been another one's then.
/// An image that is gone says nothing against it.
pub(super) fn made_right(c: &mut Client, want: &Want, v: &ContainerView) -> Result<bool, String> {
    if want.request.platform.is_none() {
        return Ok(true);
    }
    let all = all(c)?;
    let its = all.iter().find(|i| i.digest == v.image_digest);
    Ok(its.is_none_or(|i| fits(want, &i.platform)))
}

/// Whether an image for `platform` is one for `want`.
pub(super) fn fits(want: &Want, platform: &Platform) -> bool {
    let asked = want.request.platform.as_ref();
    asked.is_none_or(|p| is_for(p, platform))
}

/// Whether an image for `platform` runs as `asked`. One whose config leaves it out (made by hand, or by an old builder) is
/// one for any, as it is to the engine (`doze-runspec`'s `check_platform`).
fn is_for(asked: &Platform, platform: &Platform) -> bool {
    platform.os.is_empty() || platform.arch.is_empty() || asked.accepts(platform)
}

/// Why the image that came for `want` is not used: a registry that has it for one platform alone sends that one.
pub(super) fn another(want: &Want, platform: &Platform) -> String {
    let asked = want.request.platform.as_ref();
    let asked = asked.map(ToString::to_string).unwrap_or_default();
    with_the_line(format!(
        "pulling {}: no image for {asked}; there are images for {platform}",
        want.image
    ))
}

/// `why`, with what to write in the block when it is that the image is there for other platforms only.
pub(super) fn with_the_line(why: String) -> String {
    match instead(&why) {
        Some(p) => {
            format!("{why}. To run that one, write platform = \"{p}\" in the container's block")
        }
        None => why,
    }
}
