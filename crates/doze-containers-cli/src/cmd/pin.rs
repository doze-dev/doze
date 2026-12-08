//! The engine release a front door is pinned to: doze's `packaging/containers-engine.pin`, compiled into `doze`.
//! Its first line is `engine X.Y.Z`; the rest are that release's own `SHA256SUMS` lines, copied byte for byte (the
//! file `tools/engine-pin.ts` writes). `dzc` has no pin: it is the engine's own release, so its version is the
//! engine's and the release's `SHA256SUMS` is fetched.

use super::install_plan::checksum_for;

/// An engine release, pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The engine's version.
    pub version: String,
    /// The release's `SHA256SUMS` lines (empty when the pin names none).
    pub sums: String,
}

impl Pin {
    /// The pin file's text; `None` when its first line is not `engine X.Y.Z`.
    pub(crate) fn parse(text: &str) -> Option<Pin> {
        let mut lines = text
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
        let version = lines.next()?.strip_prefix("engine ")?.trim();
        if version.is_empty() || version.contains(char::is_whitespace) {
            return None;
        }
        let sums = lines.map(|l| format!("{l}\n")).collect();
        Some(Pin {
            version: version.to_owned(),
            sums,
        })
    }

    /// The pinned sha256 of a release file, when the pin lists it.
    pub(crate) fn sha256(&self, file: &str) -> Option<String> {
        checksum_for(&self.sums, file)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_pin_is_its_version_and_the_releases_own_sums() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let text = format!(
            "engine 0.1.0\n{a}  doze-containers-0.1.0-linux-arm64.tar.gz\n{b}  doze-containers_0.1.0_arm64.deb\n"
        );
        let pin = Pin::parse(&text).unwrap();
        assert_eq!(pin.version, "0.1.0");
        assert_eq!(
            pin.sha256("doze-containers-0.1.0-linux-arm64.tar.gz"),
            Some(a)
        );
        assert_eq!(pin.sha256("doze-containers_0.1.0_arm64.deb"), Some(b));
        assert_eq!(
            pin.sha256("doze-containers-0.1.0-linux-x86_64.tar.gz"),
            None
        );
        // A pin of a version alone: its sums come from the release.
        assert_eq!(Pin::parse("engine 0.2.0\n").unwrap().sums, "");
        for bad in [
            "",
            "0.1.0\n",
            "engine \n",
            "engine 0.1 .0\n",
            "doze 0.1.0\n",
        ] {
            assert_eq!(Pin::parse(bad), None, "{bad:?}");
        }
    }
}
