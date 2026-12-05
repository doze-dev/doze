use serde::{Deserialize, Serialize};

use crate::Error;
use crate::request::Resources;

/// What to write into the container's cgroup v2 directory.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CgroupPlan {
    /// File name and exact content, in the order to write them. A file that is not listed keeps its default.
    pub files: Vec<(String, String)>,
    /// Things Docker would warn about and carry on.
    pub warnings: Vec<String>,
}

const MIN_MEMORY: i64 = 6 * 1024 * 1024;
const CPU_PERIOD: i64 = 100_000;
const MIN_SHARES: i64 = 2;
const MAX_SHARES: i64 = 262_144;

/// Checks the limits as Moby does and turns them into cgroup v2 files, as runc does. `host_cpus` is how many CPUs
/// the machine (the guest, on macOS) has.
///
/// # Errors
/// A limit Docker refuses, in Docker's wording: memory under 6 MB, swap under memory, swap with no memory, more
/// CPUs than there are, negative CPU shares, a cpuset that does not parse or names a CPU that is not there.
pub fn cgroup_plan(resources: &Resources, host_cpus: u32) -> Result<CgroupPlan, Error> {
    let mut plan = CgroupPlan::default();
    memory(resources, &mut plan)?;
    cpu(resources, host_cpus, &mut plan)?;
    if let Some(limit) = resources.pids_limit {
        let content = if limit > 0 {
            limit.to_string()
        } else {
            "max".to_owned()
        };
        plan.files.push(("pids.max".to_owned(), content));
    }
    if resources.oom_kill_disable {
        plan.warnings.push(
            "Your kernel does not support OomKillDisable. OomKillDisable discarded.".to_owned(),
        );
    }
    Ok(plan)
}

fn memory(r: &Resources, plan: &mut CgroupPlan) -> Result<(), Error> {
    let refuse = |text: &str| Err(Error::invalid(text));
    if r.memory != 0 && r.memory < MIN_MEMORY {
        return refuse("Minimum memory limit allowed is 6MB");
    }
    if r.memory > 0 && r.memory_swap > 0 && r.memory_swap < r.memory {
        return refuse("Minimum memoryswap limit should be larger than memory limit, see usage");
    }
    if r.memory == 0 && r.memory_swap > 0 {
        return refuse(
            "You should always set the Memory limit when using Memoryswap limit, see usage",
        );
    }
    if r.memory_reservation > 0 && r.memory_reservation < MIN_MEMORY {
        return refuse("Minimum memory reservation allowed is 6MB");
    }
    if r.memory > 0 && r.memory_reservation > 0 && r.memory < r.memory_reservation {
        return refuse(
            "Minimum memory limit can not be less than memory reservation limit, see usage",
        );
    }
    let mut put = |file: &str, content: String| plan.files.push((file.to_owned(), content));
    if r.memory > 0 {
        put("memory.max", r.memory.to_string());
        // Docker's default: with a memory limit and no swap setting, memory plus swap is twice the memory.
        match r.memory_swap {
            0 => put("memory.swap.max", r.memory.to_string()),
            swap if swap < 0 => put("memory.swap.max", "max".to_owned()),
            swap => put("memory.swap.max", (swap - r.memory).to_string()),
        }
    } else if r.memory_swap < 0 {
        put("memory.swap.max", "max".to_owned());
    }
    if r.memory_reservation > 0 {
        put("memory.low", r.memory_reservation.to_string());
    }
    Ok(())
}

fn cpu(r: &Resources, host_cpus: u32, plan: &mut CgroupPlan) -> Result<(), Error> {
    let mut put = |file: &str, content: String| plan.files.push((file.to_owned(), content));
    let most = i64::from(host_cpus).saturating_mul(1_000_000_000);
    // The kernel's smallest quota is 1 ms in a 100 ms period: a hundredth of a CPU.
    if r.nano_cpus < 0 || r.nano_cpus > most || (1..10_000_000).contains(&r.nano_cpus) {
        return Err(Error::invalid(format!(
            "range of CPUs is from 0.01 to {host_cpus}.00, as there are only {host_cpus} CPUs available"
        )));
    }
    if r.nano_cpus > 0 {
        let quota = r.nano_cpus / (1_000_000_000 / CPU_PERIOD);
        put("cpu.max", format!("{quota} {CPU_PERIOD}"));
    }
    if r.cpu_shares < 0 {
        return Err(Error::invalid(format!(
            "invalid CPU shares: {}",
            r.cpu_shares
        )));
    }
    if r.cpu_shares > 0 {
        put(
            "cpu.weight",
            cpu_weight(r.cpu_shares.unsigned_abs()).to_string(),
        );
    }
    if !r.cpuset_cpus.is_empty() {
        check_cpuset(&r.cpuset_cpus, host_cpus)?;
        put("cpuset.cpus", r.cpuset_cpus.clone());
    }
    Ok(())
}

/// Converts cgroup v1 CPU shares (2 to 262144) to a cgroup v2 weight (1 to 10000) as runc does from 1.3.0 on: a
/// curve through the two ends and the defaults, so that the default 1024 shares become the default weight 100.
/// With `l = log2(shares)` the weight is `ceil(10 ^ ((l*l + 125*l) / 612 - 7/34))`. Shares outside the range are
/// brought into it. (runc 1.2 and earlier used the straight line `1 + (shares - 2) * 9999 / 262142`, which gives 39
/// for 1024.)
#[must_use]
pub fn cpu_weight(shares: u64) -> u64 {
    if shares == 0 {
        return 0;
    }
    if shares <= MIN_SHARES.unsigned_abs() {
        return 1;
    }
    if shares >= MAX_SHARES.unsigned_abs() {
        return 10_000;
    }
    // Every value in range fits an f64 exactly and the result is at most 10000.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    {
        let l = (shares as f64).log2();
        let exponent = (l * l + 125.0 * l) / 612.0 - 7.0 / 34.0;
        (10f64.powf(exponent).ceil() as u64).clamp(1, 10_000)
    }
}

/// `0-2,4`: numbers and ranges, each CPU below `host_cpus`.
fn check_cpuset(text: &str, host_cpus: u32) -> Result<(), Error> {
    let bad = || {
        Error::invalid(format!(
            "Invalid value {text} for cpuset cpus: invalid format: {text}"
        ))
    };
    let number = |digits: &str| {
        let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        digits.parse::<u32>().ok().filter(|_| plain).ok_or_else(bad)
    };
    let mut highest = 0;
    for part in text.split(',') {
        let (low, high) = match part.split_once('-') {
            Some((low, high)) => (number(low)?, number(high)?),
            None => {
                let one = number(part)?;
                (one, one)
            }
        };
        if high < low {
            return Err(bad());
        }
        highest = highest.max(high);
    }
    if highest >= host_cpus {
        let available = match host_cpus {
            0 => String::new(),
            1 => "0".to_owned(),
            n => format!("0-{}", n - 1),
        };
        return Err(Error::invalid(format!(
            "Requested CPUs are not available - requested {text}, available: {available}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: i64 = 1024 * 1024;

    fn files(r: &Resources) -> Vec<(String, String)> {
        cgroup_plan(r, 8).unwrap().files
    }

    fn file(r: &Resources, name: &str) -> Option<String> {
        files(r)
            .into_iter()
            .find(|(f, _)| f == name)
            .map(|(_, c)| c)
    }

    fn err(r: &Resources) -> String {
        cgroup_plan(r, 8).unwrap_err().to_string()
    }

    #[test]
    fn nothing_asked_nothing_written() {
        assert!(files(&Resources::default()).is_empty());
    }

    #[test]
    fn memory_and_swap() {
        let r = Resources {
            memory: 512 * MB,
            ..Resources::default()
        };
        assert_eq!(file(&r, "memory.max").unwrap(), "536870912");
        assert_eq!(file(&r, "memory.swap.max").unwrap(), "536870912");
        let r = Resources {
            memory: 512 * MB,
            memory_swap: 768 * MB,
            ..Resources::default()
        };
        assert_eq!(file(&r, "memory.swap.max").unwrap(), "268435456");
        let r = Resources {
            memory: 512 * MB,
            memory_swap: 512 * MB,
            ..Resources::default()
        };
        assert_eq!(file(&r, "memory.swap.max").unwrap(), "0");
        let r = Resources {
            memory: 512 * MB,
            memory_swap: -1,
            ..Resources::default()
        };
        assert_eq!(file(&r, "memory.swap.max").unwrap(), "max");
        let r = Resources {
            memory_reservation: 64 * MB,
            ..Resources::default()
        };
        assert_eq!(
            files(&r),
            [("memory.low".to_owned(), "67108864".to_owned())]
        );
    }

    #[test]
    fn memory_errors_are_dockers() {
        let base = Resources::default;
        assert_eq!(
            err(&Resources {
                memory: 5 * MB,
                ..base()
            }),
            "Minimum memory limit allowed is 6MB"
        );
        assert_eq!(
            err(&Resources {
                memory: 100 * MB,
                memory_swap: 50 * MB,
                ..base()
            }),
            "Minimum memoryswap limit should be larger than memory limit, see usage"
        );
        assert_eq!(
            err(&Resources {
                memory_swap: 50 * MB,
                ..base()
            }),
            "You should always set the Memory limit when using Memoryswap limit, see usage"
        );
        assert_eq!(
            err(&Resources {
                memory_reservation: MB,
                ..base()
            }),
            "Minimum memory reservation allowed is 6MB"
        );
        assert_eq!(
            err(&Resources {
                memory: 10 * MB,
                memory_reservation: 20 * MB,
                ..base()
            }),
            "Minimum memory limit can not be less than memory reservation limit, see usage"
        );
    }

    #[test]
    fn cpus_shares_and_sets() {
        let r = Resources {
            nano_cpus: 1_500_000_000,
            ..Resources::default()
        };
        assert_eq!(file(&r, "cpu.max").unwrap(), "150000 100000");
        let r = Resources {
            nano_cpus: 10_000_000,
            ..Resources::default()
        };
        assert_eq!(file(&r, "cpu.max").unwrap(), "1000 100000");
        assert_eq!(
            err(&Resources {
                nano_cpus: 9_000_000_000,
                ..Resources::default()
            }),
            "range of CPUs is from 0.01 to 8.00, as there are only 8 CPUs available"
        );
        for (shares, weight) in [
            (1, 1),
            (2, 1),
            (512, 59),
            (1024, 100),
            (2048, 174),
            (262_144, 10_000),
            (300_000, 10_000),
        ] {
            assert_eq!(cpu_weight(shares), weight, "{shares}");
        }
        let r = Resources {
            cpu_shares: 1024,
            cpuset_cpus: "0-2,4".into(),
            ..Resources::default()
        };
        assert_eq!(file(&r, "cpu.weight").unwrap(), "100");
        assert_eq!(file(&r, "cpuset.cpus").unwrap(), "0-2,4");
        let r = Resources {
            cpu_shares: 1,
            ..Resources::default()
        };
        assert_eq!(file(&r, "cpu.weight").unwrap(), "1");
        let r = Resources {
            cpu_shares: 300_000,
            ..Resources::default()
        };
        assert_eq!(file(&r, "cpu.weight").unwrap(), "10000");
        let r = Resources {
            cpu_shares: -1,
            ..Resources::default()
        };
        assert_eq!(err(&r), "invalid CPU shares: -1");
        assert_eq!(
            err(&Resources {
                cpuset_cpus: "0-8".into(),
                ..Resources::default()
            }),
            "Requested CPUs are not available - requested 0-8, available: 0-7"
        );
        for bad in ["a", "3-1", "1,,2", "-1", "1-"] {
            let r = Resources {
                cpuset_cpus: bad.into(),
                ..Resources::default()
            };
            assert_eq!(
                err(&r),
                format!("Invalid value {bad} for cpuset cpus: invalid format: {bad}")
            );
        }
    }

    #[test]
    fn pids_and_the_oom_warning() {
        let r = Resources {
            pids_limit: Some(100),
            ..Resources::default()
        };
        assert_eq!(file(&r, "pids.max").unwrap(), "100");
        let r = Resources {
            pids_limit: Some(-1),
            ..Resources::default()
        };
        assert_eq!(file(&r, "pids.max").unwrap(), "max");
        let r = Resources {
            oom_kill_disable: true,
            ..Resources::default()
        };
        assert_eq!(cgroup_plan(&r, 8).unwrap().warnings.len(), 1);
    }
}
