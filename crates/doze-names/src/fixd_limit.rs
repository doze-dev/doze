//! What fixd remembers: when each verb was last done (the rate limits' memory, [`super::LIMITS`], in root's file
//! between runs and in the process as a floor), and the line each answer leaves in its log (refusals coalesced, the
//! log rolled at [`LOG_MAX`]).

use super::{Refusal, Verb, limit};
use std::time::{Duration, SystemTime};

/// When each verb was last done, kept between runs (root's file, [`STATE`](super::STATE)): the rate limits' memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limiter {
    /// Times each verb was done within the last hour, as milliseconds since 1970.
    done: Vec<(Verb, u64)>,
}

fn millis(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

const HOUR_MS: u64 = 3_600_000;

impl Limiter {
    /// The limiter as its file says (`<verb> <millis>` a line); a line it cannot read is dropped, and so is a time
    /// over an hour ahead of `now` (a clock set back would otherwise hold a verb off for good).
    pub fn from_text(text: &str, now: SystemTime) -> Limiter {
        let now = millis(now);
        let done = text
            .lines()
            .filter_map(|l| {
                let (w, t) = l.split_once(' ')?;
                Some((Verb::from_word(w)?, t.trim().parse::<u64>().ok()?))
            })
            .filter(|(_, t)| *t <= now.saturating_add(HOUR_MS) && now.saturating_sub(*t) < HOUR_MS)
            .collect();
        Limiter { done }
    }

    /// The file's text.
    pub fn text(&self) -> String {
        self.done
            .iter()
            .map(|(v, t)| format!("{} {t}\n", v.word()))
            .collect()
    }

    /// Whether `v` may be done at `now`; when not, how long until it may.
    pub fn check(&self, v: Verb, now: SystemTime) -> Result<(), Duration> {
        let l = limit(v);
        let now = millis(now);
        let gap = u64::try_from(l.gap.as_millis()).unwrap_or(u64::MAX);
        let mine: Vec<u64> = self
            .done
            .iter()
            .filter(|(w, t)| *w == v && now.saturating_sub(*t) < HOUR_MS)
            .map(|(_, t)| *t)
            .collect();
        if let Some(last) = mine.iter().max()
            && now.saturating_sub(*last) < gap
        {
            return Err(Duration::from_millis(gap - now.saturating_sub(*last)));
        }
        if mine.len() >= l.per_hour {
            let oldest = mine.iter().min().copied().unwrap_or(now);
            return Err(Duration::from_millis(
                (oldest + HOUR_MS).saturating_sub(now).max(1),
            ));
        }
        Ok(())
    }

    /// Both limiters' times together: the in-process floor and what the file says. A file that was emptied, cut short
    /// or corrupted can only add to what the process saw, never take it away (the limits fail closed).
    pub fn merged(&self, other: &Limiter) -> Limiter {
        let mut done = self.done.clone();
        for d in &other.done {
            if !done.contains(d) {
                done.push(*d);
            }
        }
        Limiter { done }
    }

    /// `v` was done at `now`; what is over an hour old is forgotten.
    pub fn record(&mut self, v: Verb, now: SystemTime) {
        let now = millis(now);
        self.done.retain(|(_, t)| now.saturating_sub(*t) < HOUR_MS);
        self.done.push((v, now));
    }
}

/// The log line for an answer: when (UTC), who, which verb, and how it ended.
pub fn audit_line(
    when: SystemTime,
    peer: (Option<u32>, Option<i32>),
    verb: Option<Verb>,
    result: &Result<String, Refusal>,
) -> String {
    let secs = when
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (y, mo, d) = crate::ca_cert::civil_from_days(i64::try_from(secs / 86_400).unwrap_or(0));
    let day = secs % 86_400;
    let show = |v: Option<String>| v.unwrap_or_else(|| "?".into());
    let outcome = match result {
        Ok(_) => "ok".to_owned(),
        // One line per answer: whatever a failed command said (its stderr) never breaks the line.
        Err(r) => format!("refused={} ({})", r.code(), one_line(&r.to_string())),
    };
    format!(
        "{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z uid={} pid={} verb={} {outcome}\n",
        day / 3600,
        day % 3600 / 60,
        day % 60,
        show(peer.0.map(|u| u.to_string())),
        show(peer.1.map(|p| p.to_string())),
        verb.map_or("?", Verb::word),
    )
}

/// `text` with every control character (a newline from a command's stderr, say) made a space.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// How often a refusal of one kind is written to the log: one line per kind per window, the rest counted.
pub const COALESCE: Duration = Duration::from_secs(10);

/// Refusal lines held back: per refusal code, when its last line was written and how many since.
#[derive(Debug, Default)]
pub struct Coalesce {
    kinds: Vec<(&'static str, SystemTime, u32)>,
}

impl Coalesce {
    /// Whether a refusal of `code` at `now` gets a line: `Some(n)` with the `n` like it held back since the last
    /// line, or `None` (held back, counted).
    pub fn admit(&mut self, code: &'static str, now: SystemTime) -> Option<u32> {
        match self.kinds.iter_mut().find(|(c, _, _)| *c == code) {
            Some((_, at, held)) if now.duration_since(*at).is_ok_and(|d| d < COALESCE) => {
                *held += 1;
                None
            }
            Some((_, at, held)) => {
                *at = now;
                Some(std::mem::take(held))
            }
            None => {
                self.kinds.push((code, now, 0));
                Some(0)
            }
        }
    }

    /// What is still held back, per code (said once when fixd exits).
    pub fn drain(&mut self) -> Vec<(&'static str, u32)> {
        self.kinds
            .drain(..)
            .filter(|(_, _, n)| *n > 0)
            .map(|(c, _, n)| (c, n))
            .collect()
    }
}

/// The log line with how many refusals like it were held back before it.
pub fn with_held(line: &str, held: u32) -> String {
    if held == 0 {
        return line.to_owned();
    }
    format!("{} (+{held} like it held back)\n", line.trim_end())
}

/// Past this many bytes the log is moved to `<log>.1` (one generation; the older one goes) before the next line.
pub const LOG_MAX: u64 = 1_000_000;

/// fixd's files as root keeps them: the limiter's state (mode 0600) and the log (0644, rolled at [`LOG_MAX`]). Both
/// are opened without following a symlink, so nothing put in their place is written through.
#[cfg(unix)]
#[derive(Debug)]
pub struct Files {
    pub state: std::path::PathBuf,
    pub log: std::path::PathBuf,
}

#[cfg(unix)]
impl super::Keep for Files {
    fn load(&self) -> String {
        std::fs::read_to_string(&self.state).unwrap_or_default()
    }

    fn save(&self, text: &str) -> Result<(), String> {
        use std::io::Write;
        let tmp = self.state.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        doze_os::fs::open_nofollow(&tmp, false, 0o600)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .and_then(|()| std::fs::rename(&tmp, &self.state))
            .map_err(|e| format!("{}: {e}", self.state.display()))
    }

    fn log(&self, line: &str) {
        use std::io::Write;
        if std::fs::symlink_metadata(&self.log).is_ok_and(|m| m.len() >= LOG_MAX) {
            let mut old = self.log.clone().into_os_string();
            old.push(".1");
            let _ = std::fs::rename(&self.log, old);
        }
        if let Ok(mut f) = doze_os::fs::open_nofollow(&self.log, true, 0o644) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}
