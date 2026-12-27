//! Containers that keep nothing: without a volume, what one writes is deleted when doze makes it again, as it does when its
//! block changes. `doze lint` says so each time it is asked, and `doze up` once for each block, for many a container has
//! nothing to keep.

use crate::notice::Notices;
use doze_config::Config;
use doze_daemon::ctl::RunDir;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The one line for all of `blocks`; `None` when there are none.
fn line(blocks: &[String]) -> Option<String> {
    let (has, it, one) = match blocks {
        [] => return None,
        [_] => ("has", "it", "it"),
        _ => ("have", "they", "one"),
    };
    let writes = if blocks.len() == 1 { "writes" } else { "write" };
    let them = if blocks.len() == 1 { "it" } else { "them" };
    Some(format!(
        "{} {has} no volume: what {it} {writes} is deleted when doze makes {them} again, as it does when the block changes in doze.hcl. Give {one} a `volume` to keep what is written there",
        blocks.join(", ")
    ))
}

/// For `doze lint`.
pub(crate) fn warning(cfg: &Config) -> Option<String> {
    line(&doze_daemon::container::without_volume(cfg))
}

/// For the end of a `doze up` that worked: the containers are made by then, and what their images keep is known.
pub(crate) fn once(run: &RunDir, cfg: &Config, notices: &mut Notices) {
    let file = told_in(run);
    let told = std::fs::read(&file).unwrap_or_default();
    let mut told: BTreeSet<String> = serde_json::from_slice(&told).unwrap_or_default();
    let mut new = doze_daemon::container::without_volume(cfg);
    new.retain(|b| told.insert(b.clone()));
    let Some(said) = line(&new) else {
        return;
    };
    notices.add(said);
    // One that cannot be written down is said again.
    if let Ok(text) = serde_json::to_vec(&told) {
        let _ = std::fs::write(&file, text);
    }
}

fn told_in(run: &RunDir) -> PathBuf {
    run.path().join("told-no-volume.json")
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn the_line_names_the_blocks_and_the_way_out() {
        let one = line(&["web".into()]).unwrap_or_default();
        assert!(
            one.starts_with(
                "web has no volume: what it writes is deleted when doze makes it again"
            ),
            "{one}"
        );
        let two = line(&["web".into(), "mail".into()]).unwrap_or_default();
        assert!(
            two.starts_with(
                "web, mail have no volume: what they write is deleted when doze makes them again"
            ) && two.contains("`volume`"),
            "{two}"
        );
        assert_eq!(line(&[]), None);
    }
}
