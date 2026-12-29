//! What a process listens at on Linux: `/proc/net/tcp` and `tcp6` name each listening socket by a number, and a process's
//! `/proc/<pid>/fd` has the sockets that it holds by the same.

use super::At;
use std::collections::BTreeMap;

/// Who listens at one port: the sockets, and where each does.
#[derive(Debug)]
pub(super) struct Look {
    sockets: BTreeMap<u64, At>,
}

impl Look {
    /// `None`: the system does not say.
    pub(super) fn at_port(port: u16) -> Option<Look> {
        let four = std::fs::read_to_string("/proc/net/tcp").ok()?;
        // A machine without IPv6 has no second list.
        let six = std::fs::read_to_string("/proc/net/tcp6").unwrap_or_default();
        let sockets = [four, six].iter().flat_map(|t| of_list(t, port)).collect();
        Some(Look { sockets })
    }

    /// Whether one program at the port is known to be all there are.
    pub(super) fn only_one(&self) -> bool {
        self.sockets.len() == 1
    }

    /// Where `pid` listens at the port; `None`: nowhere, or it is not ours to look at.
    pub(super) fn at(&mut self, pid: u32) -> Option<At> {
        if self.sockets.is_empty() {
            return None;
        }
        let files = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
        files
            .flatten()
            .filter_map(|f| {
                let to = std::fs::read_link(f.path()).ok()?;
                let number = to.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?;
                self.sockets.get(&number.parse().ok()?).copied()
            })
            .max()
    }
}

/// `sl local_address rem_address st tx:rx tr:when retrnsmt uid timeout inode …`, in hexadecimal but for the last three; `0A`
/// is LISTEN. The sockets that listen at `port`, by their numbers.
fn of_list(text: &str, port: u16) -> Vec<(u64, At)> {
    let row = |l: &str| {
        let words: Vec<&str> = l.split_whitespace().collect();
        let (host, its) = words.get(1)?.split_once(':')?;
        if *words.get(3)? != "0A" || u16::from_str_radix(its, 16).ok()? != port {
            return None;
        }
        let number = words.get(9)?.parse().ok()?;
        let at = match host {
            h if h.ends_with("0100007F") => At::Here,
            // Every address of IPv6 takes IPv4 too, unless its program asked otherwise, which is not in the list.
            h if h.chars().all(|c| c == '0') => At::Every,
            "00000000000000000000000001000000" => At::Six,
            _ => return None,
        };
        Some((number, at))
    };
    text.lines().skip(1).filter_map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_where_each_socket_listens() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11 1 0
   1: 00000000:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12 1 0
   2: 0100007F:1538 0100007F:C001 01 00000000:00000000 00:00000000 00000000  1000        0 13 1 0
   3: 0100007F:1539 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 14 1 0
   4: 0201A8C0:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 15 1 0
   5: 00000000000000000000000001000000:1538 0:0 0A 0:0 00:0 0 0 0 16
   6: 0100007F:1538
";
        assert_eq!(
            of_list(tcp, 0x1538),
            [(11, At::Here), (12, At::Every), (16, At::Six)]
        );
        assert_eq!(of_list("", 1), []);
    }
}
