//! What fixd remembers: when each verb was last done (the rate limits' memory, [`super::LIMITS`], in root's file
//! between runs), and the line each answer leaves in its log.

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
        Err(r) => format!("refused={} ({r})", r.code()),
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
