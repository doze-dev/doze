//! Whether a person was put into a group after this process began: a process keeps the groups of the login it was
//! started from, so a daemon can be refused what a new shell of the same person may open.

use std::path::Path;

/// Whether the group that `file` belongs to has this person in it (`/etc/group`), and this process not.
pub(super) fn joined_since(file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(gid) = std::fs::metadata(file).map(|m| m.gid()) else {
        return false;
    };
    let has = rustix::process::getegid().as_raw() == gid
        || rustix::process::getgroups().is_ok_and(|all| all.iter().any(|g| g.as_raw() == gid));
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    let uid = rustix::process::getuid().as_raw();
    !has && lists(&read("/etc/passwd"), &read("/etc/group"), uid, gid)
}

/// Whether `group` lists the user `uid` of `passwd` as a member of `gid`.
fn lists(passwd: &str, group: &str, uid: u32, gid: u32) -> bool {
    let id = |field: Option<&str>| field.and_then(|v| v.parse::<u32>().ok());
    let name = passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (id(fields.nth(1)) == Some(uid)).then_some(name)
    });
    let Some(name) = name else {
        return false;
    };
    group.lines().any(|line| {
        let mut fields = line.split(':').skip(2);
        id(fields.next()) == Some(gid)
            && fields
                .next()
                .is_some_and(|members| members.split(',').any(|m| m == name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_is_one_that_the_groups_own_line_names() {
        let passwd = "root:x:0:0::/root:/bin/sh\nann:x:1000:1001::/home/ann:/bin/bash\nan:x:1002:1002::/:/bin/sh\n";
        let group = "root:x:0:\ndoze-containers:x:988:bob,ann\ndocker:x:999:bob\nbroken\n";
        assert!(lists(passwd, group, 1000, 988));
        assert!(!lists(passwd, group, 1000, 999));
        assert!(!lists(passwd, group, 1002, 988), "an is not ann");
        assert!(!lists(passwd, group, 7, 988));
    }

    #[test]
    fn a_file_of_this_processs_own_group_is_no_news() {
        let dir = std::env::temp_dir();
        let file = dir.join(format!("doze-groups-{}", std::process::id()));
        std::fs::write(&file, "").unwrap();
        assert!(!joined_since(&file));
        std::fs::remove_file(&file).unwrap();
        assert!(!joined_since(&file), "one that is not there");
    }
}
