//! Linux reads `/proc`: no process is started to look.

/// The fields of `/proc/<pid>/stat` after the name: the name is in brackets and may hold spaces and brackets, so
/// the fields are counted from the last `)`. Index 0 is the state, 2 the group, 19 the start in ticks.
fn stat(pid: u32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = stat.rsplit_once(')')?.1;
    Some(after.split_whitespace().map(str::to_owned).collect())
}

/// Whether `pid` has exited and only waits to be reaped.
pub(crate) fn zombie(pid: u32) -> bool {
    stat(pid).is_some_and(|f| f.first().is_some_and(|s| s == "Z" || s == "X"))
}

/// Whether `pid` was stopped where it stands (Ctrl-Z) and has not been continued.
pub(crate) fn stopped(pid: u32) -> bool {
    stat(pid).is_some_and(|f| f.first().is_some_and(|s| s == "T"))
}

pub(crate) fn mark(pid: u32) -> Option<String> {
    let ticks = stat(pid)?.get(19)?.clone();
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{}:{ticks}", boot.trim()))
}

pub(crate) fn boot_secs() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    stat.lines()
        .find_map(|l| l.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()
}

pub(crate) fn group_members(pgid: u32) -> std::io::Result<Vec<u32>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc")?.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Some(f) = stat(pid) else { continue };
        let dead = f.first().is_some_and(|s| s == "Z" || s == "X");
        if !dead && f.get(2).and_then(|g| g.parse().ok()) == Some(pgid) {
            out.push(pid);
        }
    }
    Ok(out)
}

/// `entry`: the variable's name and its `=`.
pub(crate) fn var(pid: u32, entry: &str) -> Option<String> {
    let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let mut all = env.split(|b| *b == 0);
    let value = all.find_map(|e| e.strip_prefix(entry.as_bytes()))?;
    String::from_utf8(value.to_vec()).ok()
}

pub(crate) fn carries(pid: u32, entry: &str) -> Option<bool> {
    let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    Some(env.split(|b| *b == 0).any(|e| e == entry.as_bytes()))
}

pub(crate) fn command(pid: u32) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    Some(args.join(" "))
}
