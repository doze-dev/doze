use serde::{Deserialize, Serialize};

use crate::Error;

/// Which system-call filter the container runs under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Seccomp {
    /// The engine's default profile.
    #[default]
    Default,
    /// No filter.
    Unconfined,
}

/// What the `--security-opt` values of a request add up to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Security {
    /// Whether the process is barred from gaining privileges through `execve` (setuid files, file capabilities).
    pub no_new_privileges: bool,
    /// The system-call filter.
    pub seccomp: Seccomp,
    /// Whether the masked and read-only paths under `/proc` and `/sys` are left open (`systempaths=unconfined`).
    pub system_paths_unconfined: bool,
    /// Options that were accepted and have no effect here, each with the reason.
    pub notes: Vec<String>,
}

/// Reads `--security-opt` values as Moby does: `no-new-privileges[=true|false]`, `seccomp=unconfined`,
/// `systempaths=unconfined`, and `apparmor=...` and `label=...`, which are accepted and noted because the guest
/// kernel has neither AppArmor nor SELinux. `=` and `:` both separate. A privileged container is unconfined.
///
/// # Errors
/// An option with no value or an unknown name (`invalid --security-opt: "x"` from the docker CLI, `invalid --security-opt 2: "x=1"` from Moby), or a custom
/// seccomp profile, which this engine does not load.
pub fn parse_security_opts(opts: &[String], privileged: bool) -> Result<Security, Error> {
    let mut security = Security::default();
    if privileged {
        security.seccomp = Seccomp::Unconfined;
        security.system_paths_unconfined = true;
    }
    for opt in opts {
        if opt == "no-new-privileges" {
            security.no_new_privileges = true;
            continue;
        }
        let Some((key, value)) = opt.split_once('=').or_else(|| opt.split_once(':')) else {
            return Err(Error::invalid(format!("invalid --security-opt: {opt:?}")));
        };
        let unknown = || Error::invalid(format!("invalid --security-opt 2: {opt:?}"));
        match key {
            "no-new-privileges" => {
                security.no_new_privileges = go_bool(value).ok_or_else(unknown)?;
            }
            "seccomp" => security.seccomp = seccomp(value)?,
            "systempaths" if value == "unconfined" => security.system_paths_unconfined = true,
            "apparmor" | "label" => security.notes.push(format!(
                "security option {key} is ignored: the Doze Containers kernel has no {}",
                if key == "apparmor" {
                    "AppArmor"
                } else {
                    "SELinux"
                }
            )),
            _ => return Err(unknown()),
        }
    }
    Ok(security)
}

fn seccomp(value: &str) -> Result<Seccomp, Error> {
    match value {
        "unconfined" => Ok(Seccomp::Unconfined),
        "builtin" => Ok(Seccomp::Default),
        _ => Err(Error::Unsupported(
            "custom seccomp profiles are not supported; use seccomp=unconfined or the default"
                .to_owned(),
        )),
    }
}

/// Go's `strconv.ParseBool`.
fn go_bool(text: &str) -> Option<bool> {
    match text {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Some(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(opts: &[&str], privileged: bool) -> Result<Security, Error> {
        let opts: Vec<String> = opts.iter().map(|s| (*s).to_owned()).collect();
        parse_security_opts(&opts, privileged)
    }

    #[test]
    fn the_options_docker_knows() {
        assert_eq!(parse(&[], false).unwrap(), Security::default());
        assert!(
            parse(&["no-new-privileges"], false)
                .unwrap()
                .no_new_privileges
        );
        assert!(
            parse(&["no-new-privileges:true"], false)
                .unwrap()
                .no_new_privileges
        );
        assert!(
            !parse(&["no-new-privileges=false"], false)
                .unwrap()
                .no_new_privileges
        );
        assert_eq!(
            parse(&["seccomp=unconfined"], false).unwrap().seccomp,
            Seccomp::Unconfined
        );
        assert_eq!(
            parse(&["seccomp:unconfined"], false).unwrap().seccomp,
            Seccomp::Unconfined
        );
        assert!(
            parse(&["systempaths=unconfined"], false)
                .unwrap()
                .system_paths_unconfined
        );
        let noted = parse(&["apparmor=unconfined", "label=disable"], false).unwrap();
        assert_eq!(noted.notes.len(), 2);
        assert!(noted.notes[0].contains("AppArmor"));
    }

    #[test]
    fn privileged_is_unconfined() {
        let got = parse(&[], true).unwrap();
        assert_eq!(got.seccomp, Seccomp::Unconfined);
        assert!(got.system_paths_unconfined);
        assert!(!got.no_new_privileges);
    }

    #[test]
    fn errors() {
        let text = |opt: &str| parse(&[opt], false).unwrap_err().to_string();
        assert_eq!(text("bogus"), "invalid --security-opt: \"bogus\"");
        assert_eq!(text("bogus=1"), "invalid --security-opt 2: \"bogus=1\"");
        assert_eq!(
            text("no-new-privileges=maybe"),
            "invalid --security-opt 2: \"no-new-privileges=maybe\""
        );
        assert!(matches!(
            parse(&["seccomp={}"], false),
            Err(Error::Unsupported(_))
        ));
    }
}
