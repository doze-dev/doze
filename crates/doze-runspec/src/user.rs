use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::Error;

/// The largest user or group id runc accepts.
pub const MAX_ID: u32 = 2_147_483_647;

const NO_PASSWD: &str = "no matching entries in passwd file";
const NO_GROUP: &str = "no matching entries in group file";
const RANGE: &str = "uids and gids must be in range 0-2147483647";

/// Who the process runs as, in numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecUser {
    /// The user id.
    pub uid: u32,
    /// The primary group id.
    pub gid: u32,
    /// The groups to give `setgroups(2)`: the primary group first (as Moby lists it), then the user's groups from
    /// `/etc/group`, then the ones added by the request.
    pub additional_gids: Vec<u32>,
    /// The home directory from `/etc/passwd`, empty if the entry's is; `/` when the user has no entry.
    pub home: String,
}

struct PasswdLine {
    name: String,
    uid: u32,
    gid: u32,
    home: String,
}

struct GroupLine {
    name: String,
    gid: u32,
    members: Vec<String>,
}

/// Lines as the `user` package that Docker ships reads them: blank lines and `#` comments are passed over and
/// missing fields are empty. Bytes that are not UTF-8 are replaced, never refused.
fn lines(contents: &[u8]) -> impl Iterator<Item = Vec<String>> + '_ {
    contents.split(|b| *b == b'\n').filter_map(|raw| {
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        (!line.is_empty() && !line.starts_with('#'))
            .then(|| line.split(':').map(str::to_owned).collect())
    })
}

fn field(parts: &[String], at: usize) -> &str {
    parts.get(at).map_or("", String::as_str)
}

/// An id field: digits only, no more than [`MAX_ID`].
fn number(parts: &[String], at: usize) -> Option<u32> {
    let text = field(parts, at);
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    text.parse().ok().filter(|n| digits && *n <= MAX_ID)
}

/// A group id field read the way Docker reads it: 0 when it is missing or not a number.
fn number_or_zero(parts: &[String], at: usize) -> u32 {
    number(parts, at).unwrap_or(0)
}

fn passwd(contents: &[u8]) -> impl Iterator<Item = PasswdLine> + '_ {
    lines(contents).filter_map(|p| {
        Some(PasswdLine {
            name: field(&p, 0).to_owned(),
            // Docker reads a uid that is not a number as 0, which makes a damaged line root. Here such a record
            // is passed over; a missing uid field is 0, as in Docker.
            uid: match field(&p, 2) {
                "" => 0,
                _ => number(&p, 2)?,
            },
            gid: number_or_zero(&p, 3),
            home: field(&p, 5).to_owned(),
        })
    })
}

fn groups(contents: &[u8]) -> impl Iterator<Item = GroupLine> + '_ {
    lines(contents).filter_map(|p| {
        Some(GroupLine {
            name: field(&p, 0).to_owned(),
            gid: number(&p, 2)?,
            members: field(&p, 3)
                .split(',')
                .map(str::trim_start)
                .filter(|member| !member.is_empty())
                .map(str::to_owned)
                .collect(),
        })
    })
}

fn id(value: i64) -> Result<u32, Error> {
    u32::try_from(value)
        .ok()
        .filter(|v| *v <= MAX_ID)
        .ok_or_else(|| Error::User(RANGE.to_owned()))
}

/// Resolves a user spec against the CONTENTS of the image's `/etc/passwd` and `/etc/group`, as runc's
/// `GetExecUser` and Moby's `getUser` do. A missing file is empty contents. A passwd record whose uid is there and
/// is not a number is passed over, so a damaged line never reads as root (Docker reads it as uid 0); so is a group
/// record whose gid is not a number. A gid missing from a passwd record is 0, as in Docker.
///
/// `spec` is `user`, `uid`, `user:group`, `uid:gid`, `user:gid` or `uid:group`; empty is root. Text that reads as
/// a number is always an id and needs no entry. The user's groups from `/etc/group` are added only when no group
/// was given and the user has a passwd entry. `group_add` names or numbers further groups.
///
/// # Errors
/// A name with no entry (`unable to find user bob: no matching entries in passwd file`), or an id outside
/// 0 to 2147483647.
pub fn resolve_user(
    spec: &str,
    passwd_contents: &[u8],
    group_contents: &[u8],
    group_add: &[String],
) -> Result<ExecUser, Error> {
    let (user_arg, group_arg) = spec.split_once(':').unwrap_or((spec, ""));
    let wanted_uid = user_arg.parse::<i64>().ok();
    let entry = passwd(passwd_contents).find(|u| match (user_arg, wanted_uid) {
        ("", _) => u.uid == 0,
        (_, Some(uid)) => i64::from(u.uid) == uid,
        (name, None) => u.name == name,
    });
    let (uid, mut gid, home) = match (&entry, wanted_uid) {
        (Some(e), _) => (e.uid, e.gid, e.home.clone()),
        (None, Some(uid)) => (id(uid)?, 0, "/".to_owned()),
        (None, None) if user_arg.is_empty() => (0, 0, "/".to_owned()),
        (None, None) => {
            return Err(Error::User(format!(
                "unable to find user {user_arg}: {NO_PASSWD}"
            )));
        }
    };
    let mut additional = Vec::new();
    if !group_arg.is_empty() {
        gid = explicit_group(group_arg, group_contents)?;
    } else if let Some(entry) = &entry {
        let member_of = groups(group_contents).filter(|g| g.members.contains(&entry.name));
        additional.extend(member_of.map(|g| g.gid));
    }
    // The primary group, then the groups that list the user, then `--group-add`: each once. runc keeps a group
    // the user is listed in apart from the primary one, and Alpine's `root:x:0:root` lists root in group 0; the
    // kernel keeps whatever list it is given, so a repeat would show twice in `id` ("groups=0(root),0(root)").
    let mut additional_gids = vec![gid];
    for more in additional
        .into_iter()
        .chain(added_groups(group_add, group_contents)?)
    {
        if !additional_gids.contains(&more) {
            additional_gids.push(more);
        }
    }
    Ok(ExecUser {
        uid,
        gid,
        additional_gids,
        home,
    })
}

fn explicit_group(group_arg: &str, group_contents: &[u8]) -> Result<u32, Error> {
    let wanted = group_arg.parse::<i64>().ok();
    let found = groups(group_contents).find(|g| match wanted {
        Some(gid) => i64::from(g.gid) == gid,
        None => g.name == group_arg,
    });
    match (found, wanted) {
        (Some(g), _) => Ok(g.gid),
        (None, Some(gid)) => id(gid),
        (None, None) => Err(Error::User(format!(
            "unable to find group {group_arg}: {NO_GROUP}"
        ))),
    }
}

/// `--group-add`: each by name or by number, a number needing no entry. In ascending order, each once.
fn added_groups(group_add: &[String], group_contents: &[u8]) -> Result<Vec<u32>, Error> {
    let mut gids = BTreeSet::new();
    for wanted in group_add {
        let found = groups(group_contents)
            .find(|g| g.name == *wanted || g.gid.to_string() == *wanted)
            .map(|g| g.gid);
        let gid = match (found, wanted.parse::<i64>()) {
            (Some(gid), _) => gid,
            (None, Ok(gid)) => id(gid)?,
            (None, Err(_)) => {
                return Err(Error::User(format!(
                    "Unable to find group {wanted}: {NO_GROUP}"
                )));
            }
        };
        gids.insert(gid);
    }
    Ok(gids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &[u8] = b"root:x:0:0:root:/root:/bin/sh\n\n# a comment\napp:x:1000:1000::/home/app:/bin/sh\nbroken\nodd:x:notanumber\n42:x:7:7::/seven:\n";
    const GROUP: &[u8] = b"root:x:0:root\nwheel:x:10:root,app\napp:x:1000:\ndocker:x:999:app\n";

    fn get(spec: &str) -> ExecUser {
        resolve_user(spec, PASSWD, GROUP, &[]).unwrap()
    }

    #[test]
    fn the_six_forms() {
        let app = get("app");
        assert_eq!(
            (app.uid, app.gid, app.home.as_str()),
            (1000, 1000, "/home/app")
        );
        assert_eq!(app.additional_gids, [1000, 10, 999]);
        assert_eq!(get("1000").additional_gids, [1000, 10, 999]);
        assert_eq!(
            (get("app:wheel").gid, get("app:wheel").additional_gids),
            (10, vec![10])
        );
        assert_eq!((get("1000:999").uid, get("1000:999").gid), (1000, 999));
        assert_eq!(get("app:4242").gid, 4242);
        assert_eq!(
            (get("5000:docker").uid, get("5000:docker").gid),
            (5000, 999)
        );
    }

    #[test]
    fn numbers_need_no_entry_and_empty_is_root() {
        let nobody = get("5000");
        assert_eq!(
            (nobody.uid, nobody.gid, nobody.home.as_str()),
            (5000, 0, "/")
        );
        assert_eq!(nobody.additional_gids, [0]);
        let root = get("");
        assert_eq!((root.uid, root.home.as_str()), (0, "/root"));
        assert_eq!(
            root.additional_gids,
            [0, 10],
            "group 0 once, though root is listed in it"
        );
        let bare = resolve_user("", b"", b"", &[]).unwrap();
        assert_eq!((bare.uid, bare.gid, bare.home.as_str()), (0, 0, "/"));
    }

    #[test]
    fn a_numeric_spec_is_an_id_even_if_a_name_matches() {
        assert_eq!(get("42").uid, 42);
        assert_eq!(get("7").home, "/seven");
    }

    #[test]
    fn damaged_records() {
        let err = |spec: &str| {
            resolve_user(spec, PASSWD, GROUP, &[])
                .unwrap_err()
                .to_string()
        };
        // Docker 29 runs `odd` as uid 0; here a uid that is not a number is no entry at all.
        assert_eq!(
            err("odd"),
            "unable to find user odd: no matching entries in passwd file"
        );
        // A line that stops early reads as Docker reads it: the missing ids are 0, the missing home is empty.
        let broken = get("broken");
        assert_eq!((broken.uid, broken.gid, broken.home.as_str()), (0, 0, ""));
        let short = resolve_user("nogid", b"nogid:x:1234\n", b"", &[]).unwrap();
        assert_eq!((short.uid, short.gid, short.home.as_str()), (1234, 0, ""));
        let spaced = resolve_user(
            "app",
            b"app:x:1000:1000::/h:\n",
            b"a:x:5: app, ,other\nbad:x:x:app\n",
            &[],
        );
        assert_eq!(spaced.unwrap().additional_gids, [1000, 5]);
    }

    #[test]
    fn errors_are_runcs() {
        let err = |spec: &str| {
            resolve_user(spec, PASSWD, GROUP, &[])
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            err("bob"),
            "unable to find user bob: no matching entries in passwd file"
        );
        assert_eq!(
            err("app:nogroup"),
            "unable to find group nogroup: no matching entries in group file"
        );
        assert_eq!(err("2147483648"), RANGE);
        assert_eq!(err("-1"), RANGE);
        assert_eq!(err("0:-5"), RANGE);
    }

    #[test]
    fn group_add_by_name_and_number() {
        let add = |list: &[&str]| {
            let list: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
            resolve_user("5000", PASSWD, GROUP, &list)
        };
        assert_eq!(
            add(&["docker", "77", "10", "wheel"])
                .unwrap()
                .additional_gids,
            [0, 10, 77, 999]
        );
        assert_eq!(
            add(&["nope"]).unwrap_err().to_string(),
            "Unable to find group nope: no matching entries in group file"
        );
    }
}
