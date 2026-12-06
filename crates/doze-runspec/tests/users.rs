//! Users resolved against `/etc/passwd` and `/etc/group` in the shapes real images ship.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_runspec::{ExecUser, resolve_user, with_home};

const ALPINE_PASSWD: &[u8] = b"root:x:0:0:root:/root:/bin/sh
bin:x:1:1:bin:/bin:/sbin/nologin
daemon:x:2:2:daemon:/sbin:/sbin/nologin
adm:x:3:4:adm:/var/adm:/sbin/nologin
lp:x:4:7:lp:/var/spool/lpd:/sbin/nologin
mail:x:8:12:mail:/var/mail:/sbin/nologin
operator:x:11:0:operator:/root:/sbin/nologin
www-data:x:82:82:Linux User,,,:/home/www-data:/sbin/nologin
guest:x:405:100:guest:/dev/null:/sbin/nologin
nobody:x:65534:65534:nobody:/:/sbin/nologin
";

const ALPINE_GROUP: &[u8] = b"root:x:0:root
bin:x:1:root,bin,daemon
daemon:x:2:root,bin,daemon
sys:x:3:root,bin,adm
adm:x:4:root,adm,daemon
tty:x:5:
disk:x:6:root,adm
lp:x:7:lp
mem:x:8:
kmem:x:9:
wheel:x:10:root
floppy:x:11:root
mail:x:12:mail
dialout:x:20:root
tape:x:26:root
video:x:27:root
www-data:x:82:
users:x:100:games
nogroup:x:65533:
nobody:x:65534:
";

const DEBIAN_PASSWD: &[u8] = b"root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin
www-data:x:33:33:www-data:/var/www:/usr/sbin/nologin
_apt:x:42:65534::/nonexistent:/usr/sbin/nologin
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin
postgres:x:999:999::/var/lib/postgresql:/bin/bash
";

const DEBIAN_GROUP: &[u8] = b"root:x:0:
daemon:x:1:
tty:x:5:
www-data:x:33:
staff:x:50:
users:x:100:
nogroup:x:65534:
ssl-cert:x:101:postgres
postgres:x:999:
";

const DISTROLESS_PASSWD: &[u8] = b"root:x:0:0:root:/root:/sbin/nologin
nobody:x:65534:65534:nobody:/nonexistent:/sbin/nologin
nonroot:x:65532:65532:nonroot:/home/nonroot:/sbin/nologin
";

const DISTROLESS_GROUP: &[u8] = b"root:x:0:
nobody:x:65534:
tty:x:5:
staff:x:50:
nonroot:x:65532:
";

fn user(spec: &str, passwd: &[u8], group: &[u8]) -> ExecUser {
    resolve_user(spec, passwd, group, &[]).unwrap()
}

#[test]
fn alpine_root_has_the_groups_that_docker_run_alpine_id_prints() {
    let root = user("", ALPINE_PASSWD, ALPINE_GROUP);
    assert_eq!((root.uid, root.gid, root.home.as_str()), (0, 0, "/root"));
    // uid=0(root) gid=0(root) groups=0(root),1(bin),2(daemon),3(sys),4(adm),6(disk),10(wheel),11(floppy),20(dialout),26(tape),27(video)
    assert_eq!(
        root.additional_gids,
        [0, 1, 2, 3, 4, 6, 10, 11, 20, 26, 27],
        "each group once, as `id` printed it under Docker (this test held a second 0 before, and so did `id`)"
    );
    assert_eq!(user("root", ALPINE_PASSWD, ALPINE_GROUP), root);
    assert_eq!(user("0", ALPINE_PASSWD, ALPINE_GROUP), root);
}

#[test]
fn alpine_named_users() {
    let www = user("www-data", ALPINE_PASSWD, ALPINE_GROUP);
    assert_eq!(
        (www.uid, www.gid, www.home.as_str()),
        (82, 82, "/home/www-data")
    );
    assert_eq!(www.additional_gids, [82]);
    let adm = user("adm", ALPINE_PASSWD, ALPINE_GROUP);
    assert_eq!((adm.uid, adm.gid), (3, 4));
    assert_eq!(adm.additional_gids, [4, 3, 6]);
    let explicit = user("root:root", ALPINE_PASSWD, ALPINE_GROUP);
    assert_eq!(explicit.additional_gids, [0]);
    let mixed = user("nobody:wheel", ALPINE_PASSWD, ALPINE_GROUP);
    assert_eq!(
        (mixed.uid, mixed.gid, mixed.home.as_str()),
        (65534, 10, "/")
    );
}

#[test]
fn debian_service_user() {
    let postgres = user("postgres", DEBIAN_PASSWD, DEBIAN_GROUP);
    assert_eq!((postgres.uid, postgres.gid), (999, 999));
    assert_eq!(postgres.additional_gids, [999, 101]);
    assert_eq!(postgres.home, "/var/lib/postgresql");
    let by_number = user("999", DEBIAN_PASSWD, DEBIAN_GROUP);
    assert_eq!(by_number, postgres);
    let apt = user("_apt", DEBIAN_PASSWD, DEBIAN_GROUP);
    assert_eq!(
        (apt.uid, apt.gid, apt.home.as_str()),
        (42, 65534, "/nonexistent")
    );
    let err = resolve_user("mysql", DEBIAN_PASSWD, DEBIAN_GROUP, &[]).unwrap_err();
    assert_eq!(
        err.to_string(),
        "unable to find user mysql: no matching entries in passwd file"
    );
}

#[test]
fn distroless_nonroot_and_bare_numbers() {
    let nonroot = user("nonroot", DISTROLESS_PASSWD, DISTROLESS_GROUP);
    assert_eq!(
        (nonroot.uid, nonroot.gid, nonroot.home.as_str()),
        (65532, 65532, "/home/nonroot")
    );
    assert_eq!(
        user("65532:65532", DISTROLESS_PASSWD, DISTROLESS_GROUP).additional_gids,
        [65532]
    );
    let unknown = user("1001", DISTROLESS_PASSWD, DISTROLESS_GROUP);
    assert_eq!(
        (unknown.uid, unknown.gid, unknown.home.as_str()),
        (1001, 0, "/")
    );
    assert_eq!(with_home(Vec::new(), &unknown.home), ["HOME=/"]);
}

#[test]
fn an_image_with_no_files_at_all() {
    let root = user("", b"", b"");
    assert_eq!(
        (root.uid, root.gid, root.additional_gids.as_slice()),
        (0, 0, [0].as_slice())
    );
    assert_eq!(user("1000:1000", b"", b"").gid, 1000);
    assert!(resolve_user("app", b"", b"", &[]).is_err());
    assert!(resolve_user("1000:app", b"", b"", &[]).is_err());
}

#[test]
fn odd_files_do_not_stop_resolution() {
    let passwd = b"\xff\xfe garbage\n\n   \n#root:x:0:0::/commented:\nroot:x:0:0:root:/root\r\napp:x:1000\nbad:x:zero:0::/bad:\n::::::::::\nlast:x:5:5::/last:/bin/sh";
    let root = user("root", passwd, b"");
    assert_eq!(root.home, "/root");
    assert_eq!(user("last", passwd, b"").uid, 5);
    // A line that stops before the gid reads as Docker reads it: gid 0 and no home.
    let app = user("app", passwd, b"");
    assert_eq!((app.uid, app.gid, app.home.as_str()), (1000, 0, ""));
    // A uid that is not a number must not read as uid 0, though it does in Docker.
    let err = resolve_user("bad", passwd, b"", &[])
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        "unable to find user bad: no matching entries in passwd file"
    );
}
