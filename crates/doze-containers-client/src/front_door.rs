//! Whether doze's front door is held here: the names registry (`<doze home>/names.json`, doze-names' format) names
//! its holder under `_ingress`, and that process is alive. A holder that died without rewriting the file holds
//! nothing (the app's reader, doze-desk's `machine_names`, judges it the same way): a web container's name then
//! needs its published port (docs/containers/addresses.md).

use std::path::Path;

/// The registry's key for the front door's holder.
const INGRESS: &str = "_ingress";

/// Whether a live doze program holds the front door, by the registry under `home`.
#[must_use]
pub fn held(home: &Path) -> bool {
    std::fs::read(home.join("names.json"))
        .ok()
        .is_some_and(|raw| held_by(&raw))
}

/// [`held`] from the registry's bytes, read by the caller.
#[must_use]
pub fn held_by(raw: &[u8]) -> bool {
    held_in(raw, alive)
}

/// [`held`] from the registry's bytes, with `alive` judging a pid.
pub(crate) fn held_in(raw: &[u8], alive: impl Fn(u32) -> bool) -> bool {
    serde_json::from_slice::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get(INGRESS)?.get("pid")?.as_u64())
        .and_then(|pid| u32::try_from(pid).ok())
        .is_some_and(|pid| pid != 0 && alive(pid))
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    // A process of another user answers EPERM: it is there all the same.
    match rustix::process::test_kill_process(pid) {
        Ok(()) => true,
        Err(e) => e == rustix::io::Errno::PERM,
    }
}

#[cfg(not(unix))]
fn alive(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_door_is_held_only_by_a_live_holder() {
        let file = br#"{"_ingress":{"pid":4242,"owner":"doze-app","target":"0.0.0.0:80"}}"#;
        assert!(held_in(file, |pid| pid == 4242));
        assert!(
            !held_in(file, |_| false),
            "a holder that died holds nothing"
        );
        assert!(!held_in(br#"{"web.containers.doze":{"pid":1}}"#, |_| true));
        assert!(!held_in(b"not json", |_| true));
        assert!(!held(Path::new("/nonexistent-doze-home")));
    }
}
