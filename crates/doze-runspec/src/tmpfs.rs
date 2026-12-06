use crate::Error;

/// The options a `--tmpfs` mount starts from before the user's own.
const DEFAULTS: [&str; 4] = ["noexec", "nosuid", "nodev", "rprivate"];

/// The mount flags Moby knows, each with the name of the kernel flag it sets or clears: two options of one group
/// contradict each other and the later wins.
fn flag_group(option: &str) -> Option<&'static str> {
    Some(match option {
        "ro" | "rw" => "rdonly",
        "suid" | "nosuid" => "nosuid",
        "dev" | "nodev" => "nodev",
        "exec" | "noexec" => "noexec",
        "sync" | "async" => "sync",
        "dirsync" => "dirsync",
        "remount" => "remount",
        "mand" | "nomand" => "mand",
        "atime" | "noatime" => "noatime",
        "diratime" | "nodiratime" => "nodiratime",
        "bind" => "bind",
        "rbind" => "rbind",
        "relatime" | "norelatime" => "relatime",
        "strictatime" | "nostrictatime" => "strictatime",
        "unbindable" | "runbindable" | "private" | "rprivate" | "shared" | "rshared" | "slave"
        | "rslave" => "propagation",
        _ => return None,
    })
}

const DATA_KEYS: [&str; 7] = [
    "mode",
    "uid",
    "gid",
    "nr_inodes",
    "nr_blocks",
    "mpol",
    "size",
];

/// Moby's `MergeTmpfsOptions`: of contradicting flags and repeated `key=value` settings the last stays, in its
/// place; `defaults` is dropped.
fn merge(options: &[String]) -> Result<Vec<String>, Error> {
    let mut seen: Vec<&str> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    for option in options.iter().rev() {
        if option == "defaults" {
            continue;
        }
        let group = match flag_group(option) {
            Some(group) => group,
            None => {
                let name = option.split_once('=').map(|(name, _)| name);
                match name.and_then(|n| DATA_KEYS.iter().find(|k| **k == n)) {
                    Some(known) => {
                        check_value(known, option)?;
                        known
                    }
                    None => return Err(invalid(option)),
                }
            }
        };
        if !seen.contains(&group) {
            seen.push(group);
            kept.push(option.clone());
        }
    }
    kept.reverse();
    Ok(kept)
}

/// Values the kernel would refuse at mount time are refused here, so the error comes at create and not at start.
fn check_value(key: &str, option: &str) -> Result<(), Error> {
    let value = option.split_once('=').map_or("", |(_, v)| v);
    let digits = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    let sized = |v: &str| {
        let number = v
            .strip_suffix(['k', 'K', 'm', 'M', 'g', 'G', '%'])
            .unwrap_or(v);
        digits(number)
    };
    let fine = match key {
        "size" | "nr_inodes" | "nr_blocks" => sized(value),
        "mode" => {
            !value.is_empty()
                && value.len() <= 4
                && value.bytes().all(|b| (b'0'..=b'7').contains(&b))
        }
        "uid" | "gid" => digits(value) && value.parse::<u32>().is_ok(),
        _ => !value.is_empty(),
    };
    if fine { Ok(()) } else { Err(invalid(option)) }
}

/// Moby's wording: the option split at its first `=`, printed as Go prints a list of quoted strings.
fn invalid(option: &str) -> Error {
    let parts: Vec<String> = option
        .splitn(2, '=')
        .map(|part| format!("{part:?}"))
        .collect();
    Error::invalid(format!("invalid tmpfs option [{}]", parts.join(" ")))
}

/// The mount options of a `--tmpfs PATH[:OPTIONS]` mount: `noexec,nosuid,nodev,rprivate`, then the user's, merged.
pub(crate) fn map_options(raw: &str) -> Result<Vec<String>, Error> {
    let mut options: Vec<String> = DEFAULTS.iter().map(|s| (*s).to_owned()).collect();
    if !raw.is_empty() {
        options.extend(raw.split(',').map(str::to_owned));
    }
    merge(&options)
}

/// The mount options of a `--mount type=tmpfs` mount, by Moby's `ConvertTmpfsOptions` on top of the same defaults: the size is written with the
/// largest of `g`, `m`, `k` that divides it, the mode in octal.
pub(crate) fn mount_options(
    size_bytes: i64,
    mode: u32,
    read_only: bool,
) -> Result<Vec<String>, Error> {
    if size_bytes < 0 {
        return Err(Error::invalid(
            "invalid mount config for type \"tmpfs\": size must not be negative",
        ));
    }
    let mut raw: Vec<String> = Vec::new();
    if read_only {
        raw.push("ro".to_owned());
    }
    if mode != 0 {
        raw.push(format!("mode={:o}", mode & 0o7777));
    }
    if size_bytes != 0 {
        let units = [("g", 1i64 << 30), ("m", 1 << 20), ("k", 1 << 10), ("", 1)];
        let (suffix, divisor) = units
            .into_iter()
            .find(|(_, divisor)| size_bytes % divisor == 0)
            .unwrap_or(("", 1));
        raw.push(format!("size={}{suffix}", size_bytes / divisor));
    }
    map_options(&raw.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_overrides() {
        assert_eq!(
            map_options("").unwrap(),
            ["noexec", "nosuid", "nodev", "rprivate"]
        );
        assert_eq!(
            map_options("exec").unwrap(),
            ["nosuid", "nodev", "rprivate", "exec"]
        );
        assert_eq!(
            map_options("rw,noexec,nosuid,size=65536k").unwrap(),
            ["nodev", "rprivate", "rw", "noexec", "nosuid", "size=65536k"]
        );
        assert_eq!(
            map_options("size=1m,size=2m,defaults")
                .unwrap()
                .last()
                .unwrap(),
            "size=2m"
        );
        assert_eq!(
            map_options("shared").unwrap(),
            ["noexec", "nosuid", "nodev", "shared"]
        );
        assert!(map_options("mode=1777,uid=1000,gid=1000,nr_inodes=10k,size=50%").is_ok());
    }

    #[test]
    fn bad_options_fail_in_mobys_words() {
        let text = |raw: &str| map_options(raw).unwrap_err().to_string();
        assert_eq!(text("bogus"), "invalid tmpfs option [\"bogus\"]");
        assert_eq!(text("foo=bar"), "invalid tmpfs option [\"foo\" \"bar\"]");
        assert_eq!(text("exec,"), "invalid tmpfs option [\"\"]");
        assert_eq!(text("size=big"), "invalid tmpfs option [\"size\" \"big\"]");
        assert_eq!(text("mode=888"), "invalid tmpfs option [\"mode\" \"888\"]");
        assert_eq!(text("uid=bob"), "invalid tmpfs option [\"uid\" \"bob\"]");
    }

    #[test]
    fn typed_tmpfs_mounts() {
        assert_eq!(
            mount_options(0, 0, false).unwrap(),
            ["noexec", "nosuid", "nodev", "rprivate"]
        );
        let got = mount_options(64 << 20, 0o1770, true).unwrap();
        assert_eq!(
            got,
            [
                "noexec",
                "nosuid",
                "nodev",
                "rprivate",
                "ro",
                "mode=1770",
                "size=64m"
            ]
        );
        assert_eq!(
            mount_options(3 << 30, 0, false).unwrap().last().unwrap(),
            "size=3g"
        );
        assert_eq!(
            mount_options(1536, 0, false).unwrap().last().unwrap(),
            "size=1536"
        );
        assert_eq!(
            mount_options(2048, 0, false).unwrap().last().unwrap(),
            "size=2k"
        );
        assert!(mount_options(-1, 0, false).is_err());
    }
}
