//! An engine set's `manifest.json`, read back by `cargo xtask app-bundle` to check a set before packaging it (the
//! set doze-containers' `cargo xtask containers-assets` wrote and its release carries), and the sha256 of a file.
//! xtask has no JSON parser, so this reads only the shape that task writes (one file per line), and refuses
//! anything else: a manifest from somewhere other than an engine build is not one to package.

use std::process::Command;

/// What a written `manifest.json` says, read back by `cargo xtask app-bundle` to check a set before packaging it.
/// xtask has no JSON parser, so this reads only the shape the engine's `containers-assets` writes (one file per
/// line), and refuses anything else: a manifest from somewhere other than an engine build is not one to package.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) engine: String,
    pub(crate) commit: String,
    pub(crate) dirty: bool,
    /// Each file's name, size and sha256.
    pub(crate) files: Vec<(String, u64, String)>,
}

impl Written {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let value = |key: &str| {
            let prefix = format!("\"{key}\": ");
            text.lines()
                .find_map(|l| l.trim().strip_prefix(prefix.as_str())?.strip_suffix(','))
                .ok_or_else(|| format!("manifest.json has no \"{key}\""))
        };
        let string = |key: &str| -> Result<String, String> {
            let v = value(key)?;
            v.strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .filter(|v| !v.contains(['"', '\\']))
                .map(str::to_owned)
                .ok_or_else(|| format!("manifest.json: \"{key}\" is not a plain string: {v}"))
        };
        let mut files = Vec::new();
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line == "\"files\": {" {
                inside = true;
            } else if inside && line == "}" {
                inside = false;
            } else if inside {
                files.push(
                    file_line(line)
                        .ok_or_else(|| format!("manifest.json: unreadable file line {line}"))?,
                );
            }
        }
        Ok(Self {
            engine: string("engine")?,
            commit: string("commit")?,
            dirty: value("dirty")? == "true",
            files,
        })
    }

    /// A file's size and sha256, if the manifest names it.
    pub(crate) fn file(&self, name: &str) -> Option<(u64, &str)> {
        self.files
            .iter()
            .find(|(n, ..)| n == name)
            .map(|(_, bytes, sha)| (*bytes, sha.as_str()))
    }
}

/// `"name": {"bytes": N, "sha256": "hex"}`, with or without its comma.
fn file_line(line: &str) -> Option<(String, u64, String)> {
    let line = line.strip_suffix(',').unwrap_or(line);
    let (name, rest) = line.strip_prefix('"')?.split_once("\": {\"bytes\": ")?;
    let (bytes, rest) = rest.split_once(", \"sha256\": \"")?;
    let sha = rest.strip_suffix("\"}")?;
    let plain = !name.contains(['"', '\\']);
    let hex = sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit());
    if !(plain && hex) {
        return None;
    }
    Some((name.to_owned(), bytes.parse().ok()?, sha.to_owned()))
}

/// A JSON string. The values here are versions, hex digests and file names; anything else is escaped anyway.
/// sha256 of `bytes` in hex, by the system's tool (`shasum` on macOS, `sha256sum` on Linux): xtask has no
/// dependencies.
pub(crate) fn sha256(bytes: &[u8]) -> Result<String, String> {
    use std::io::Write;
    let (tool, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("shasum", &["-a", "256"])
    } else {
        ("sha256sum", &[])
    };
    let mut child = Command::new(tool)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{tool}: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let input = bytes.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let out = child
        .wait_with_output()
        .map_err(|e| format!("{tool}: {e}"))?;
    let _ = writer.join();
    let text = String::from_utf8_lossy(&out.stdout);
    let hex = text.split_whitespace().next().unwrap_or_default();
    (out.status.success() && hex.len() == 64)
        .then(|| hex.to_owned())
        .ok_or_else(|| format!("{tool} failed"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// engine/v0.1.0's manifest, as its release carries it.
    const RELEASED: &str = r#"{
  "format": 1,
  "engine": "0.1.0",
  "commit": "067cef0b575df56d3dfb45de460bc742e0f6fe6e",
  "dirty": false,
  "guest_proto": 2,
  "kernel": {"version": "6.18.58", "source_sha256": "069b19f9032c4dac8149ae4b6520c35debca0f42a9f6d52ee55ba6ca9b818013", "inputs_sha256": "4febb9727e32da77ccb7fada774242a12d5a881336ead630ce48567b970a240b"},
  "files": {
    "Image": {"bytes": 9766920, "sha256": "499e3c8bdc95d6daa888c2e4cd681942c613f5c482ca8cec1255eab8198ce625"},
    "initramfs.cpio": {"bytes": 1546752, "sha256": "0a7eea9dd889fd5d97c6bfb271fb5a3a4d9ffb2c0749533e35ddae5f86a34af8"},
    "doze-vmm": {"bytes": 244480, "sha256": "92f223dd0b5676f156f121dea2cfe545990d6b478b31315f684f5793cf7c17d0"},
    "doze-containersd": {"bytes": 5970928, "sha256": "2c45df88cb147ac81431c8adb1bee78578c1be32108009ef685aed4ddc428e81"}
  }
}
"#;

    #[test]
    fn a_released_manifest_reads_back_and_a_foreign_one_is_refused() {
        let w = Written::parse(RELEASED).unwrap();
        assert_eq!((w.engine.as_str(), w.dirty), ("0.1.0", false));
        assert_eq!(w.commit, "067cef0b575df56d3dfb45de460bc742e0f6fe6e");
        assert_eq!(w.files.len(), 4);
        assert_eq!(
            w.file("doze-vmm"),
            Some((
                244_480,
                "92f223dd0b5676f156f121dea2cfe545990d6b478b31315f684f5793cf7c17d0"
            ))
        );
        assert!(Written::parse("{\"engine\": \"x\"}").is_err());
        let odd = RELEASED.replace("\"bytes\": 244480", "\"bytes\": \"244480\"");
        assert!(
            Written::parse(&odd)
                .unwrap_err()
                .contains("unreadable file line")
        );
    }

    #[test]
    fn sha256_is_the_systems() {
        assert_eq!(
            sha256(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
