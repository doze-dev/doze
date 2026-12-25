//! The job's names and plist held byte for byte.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use crate::dirs::Dirs;

use super::*;

const USER: &str = "/Users/me";
const UID: u32 = 501;

fn job() -> Job {
    Job::engine(
        Path::new("/Users/me/.doze"),
        Path::new(USER),
        Path::new("/var/folders/x/T"),
        Path::new("/Users/me/.doze/containers/engine/0.3.0-abcdef012345"),
    )
}

#[test]
fn the_default_homes_job_is_these_names_and_this_command_line() {
    let job = job();
    assert_eq!(job.label, "dev.doze.containers");
    assert_eq!(SOCKET_NAME, "Listener");
    assert_eq!(
        job.program,
        Path::new("/Users/me/.doze/containers/engine/0.3.0-abcdef012345/doze-containerd")
    );
    assert_eq!(
        job.arguments,
        [
            "--launchd",
            "--home",
            "/Users/me/.doze",
            "--run",
            "/Users/me/.doze/containers/run",
            "--assets",
            "/Users/me/.doze/containers/engine/0.3.0-abcdef012345",
        ]
    );
    assert_eq!(
        job.socket,
        Path::new("/Users/me/.doze/containers/run/engine.sock")
    );
    assert_eq!(
        job.docker_link(),
        Path::new("/Users/me/.doze/containers/run/docker.sock")
    );
    assert_eq!(
        agent_file(Path::new(USER), &job.label),
        Path::new("/Users/me/Library/LaunchAgents/dev.doze.containers.plist")
    );
    assert_eq!(domain(UID), "gui/501");
}

/// The engine is found in a set of either name, and the newer name wins where a copy has both.
#[test]
fn the_daemon_is_found_in_a_set_of_either_name() {
    let set = std::env::temp_dir().join(format!("dcc-daemon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&set);
    std::fs::create_dir_all(&set).unwrap();
    assert_eq!(daemon_in(&set), set.join("doze-containerd"), "none there");
    for name in ["doze-containersd", "doze-containerd"] {
        std::fs::write(set.join(name), "").unwrap();
        assert_eq!(daemon_in(&set), set.join(name));
        let job = Job::engine(Path::new("/h"), Path::new(USER), Path::new("/t"), &set);
        assert_eq!(job.program, set.join(name));
    }
    std::fs::remove_dir_all(&set).unwrap();
}

/// Another home has a label of its own, by the hash that names its run directory when that falls back: a test's
/// engine never takes the person's job, and the two names of one home agree.
#[test]
fn another_home_has_its_own_label_by_the_run_directorys_hash() {
    let home = format!("/{}", "a".repeat(90));
    let label = label_for(Path::new(&home), Path::new(USER));
    let hash = label
        .strip_prefix("dev.doze.containers.")
        .expect("a hashed label");
    assert_eq!(hash.len(), 16);
    let dirs = Dirs::under(Path::new(&home), Path::new("/tmp"));
    assert!(dirs.run_fell_back);
    assert_eq!(dirs.run, Path::new(&format!("/tmp/doze-containers-{hash}")));
    let job = Job::engine(
        Path::new(&home),
        Path::new(USER),
        Path::new("/tmp"),
        Path::new("/e"),
    );
    assert_eq!(job.label, label);
    assert_eq!(
        job.socket,
        dirs.run.join("engine.sock"),
        "launchd listens where the daemon looks"
    );
    assert!(
        job.arguments
            .windows(2)
            .any(|w| w[0] == "--run" && Path::new(&w[1]) == dirs.run)
    );
    assert_ne!(
        label_for(Path::new("/Users/me/.doze-test"), Path::new(USER)),
        label_for(Path::new("/Users/me/.doze-other"), Path::new(USER))
    );
}

/// The plist, byte for byte: what launchd is given is this file and nothing else.
#[test]
fn the_plist_is_this_file() {
    let golden = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>dev.doze.containers</string>
	<key>ProgramArguments</key>
	<array>
		<string>/Users/me/.doze/containers/engine/0.3.0-abcdef012345/doze-containerd</string>
		<string>--launchd</string>
		<string>--home</string>
		<string>/Users/me/.doze</string>
		<string>--run</string>
		<string>/Users/me/.doze/containers/run</string>
		<string>--assets</string>
		<string>/Users/me/.doze/containers/engine/0.3.0-abcdef012345</string>
	</array>
	<key>Sockets</key>
	<dict>
		<key>Listener</key>
		<dict>
			<key>SockPathName</key>
			<string>/Users/me/.doze/containers/run/engine.sock</string>
			<key>SockPathMode</key>
			<integer>384</integer>
		</dict>
	</dict>
	<key>ThrottleInterval</key>
	<integer>1</integer>
	<key>AbandonProcessGroup</key>
	<true/>
	<key>ProcessType</key>
	<string>Background</string>
</dict>
</plist>
"#;
    assert_eq!(job().plist(), golden);
    assert!(!golden.contains("RunAtLoad") && !golden.contains("KeepAlive"));
}

#[test]
fn a_path_with_markup_in_it_is_written_as_text() {
    let home = Path::new("/Users/me/R&D <lab>/.doze");
    let job = Job::engine(home, Path::new(USER), Path::new("/tmp"), Path::new("/e"));
    let plist = job.plist();
    assert!(
        plist.contains("<string>/Users/me/R&amp;D &lt;lab&gt;/.doze</string>"),
        "{plist}"
    );
    assert!(!plist.contains("R&D"));
}
