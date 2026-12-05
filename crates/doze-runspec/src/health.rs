use std::time::Duration;

use doze_oci::HealthCheck;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::request::HealthOverride;

/// The command a health probe runs in the container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthConfig {
    /// The probe's argv (`CMD-SHELL` is already `/bin/sh -c ...`).
    pub argv: Vec<String>,
    /// Time between probes once the container is past its start period.
    pub interval: Duration,
    /// Time one probe may take before it counts as failed.
    pub timeout: Duration,
    /// Time after start in which failures do not count.
    pub start_period: Duration,
    /// Time between probes during the start period.
    pub start_interval: Duration,
    /// Failures in a row that make the container unhealthy.
    pub retries: u32,
}

const DEFAULT_INTERVAL: Duration = Duration::from_secs(30);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_START_INTERVAL: Duration = Duration::from_secs(5);
const DEFAULT_RETRIES: u32 = 3;
const MINIMUM_NANOS: i64 = 1_000_000;

/// Merges the request's health check over the image's (field by field, as Docker does) and fills the defaults:
/// 30 s interval, 30 s timeout, no start period, 5 s start interval, 3 retries. `Ok(None)` is "no health check":
/// none configured, `["NONE"]`, or a kind this engine does not know (which adds a note, as Docker logs a warning).
///
/// # Errors
/// A duration in the request under 1 ms or negative retries, in Docker's wording.
pub fn resolve_health(
    image: Option<&HealthCheck>,
    request: Option<&HealthOverride>,
    notes: &mut Vec<String>,
) -> Result<Option<HealthConfig>, Error> {
    let merged = merge(image, request)?;
    let Some(merged) = merged else {
        return Ok(None);
    };
    let argv: Vec<String> = match merged.test.split_first() {
        None => return Ok(None),
        Some((kind, rest)) => match kind.as_str() {
            "NONE" => return Ok(None),
            "CMD" => rest.to_vec(),
            "CMD-SHELL" => ["/bin/sh", "-c"]
                .into_iter()
                .map(str::to_owned)
                .chain(rest.iter().cloned())
                .collect(),
            other => {
                notes.push(format!(
                    "Unknown healthcheck type '{}' (expected 'CMD'); the health check is off",
                    crate::signal::clip(other)
                ));
                return Ok(None);
            }
        },
    };
    Ok(Some(HealthConfig {
        argv,
        interval: or_default(merged.interval, DEFAULT_INTERVAL),
        timeout: or_default(merged.timeout, DEFAULT_TIMEOUT),
        start_period: or_default(merged.start_period, Duration::ZERO),
        start_interval: or_default(merged.start_interval, DEFAULT_START_INTERVAL),
        retries: u32::try_from(merged.retries)
            .ok()
            .filter(|r| *r > 0)
            .unwrap_or(DEFAULT_RETRIES),
    }))
}

fn merge(
    image: Option<&HealthCheck>,
    request: Option<&HealthOverride>,
) -> Result<Option<HealthOverride>, Error> {
    let from_image = image.map(|h| HealthOverride {
        test: h.test.clone(),
        interval: h.interval,
        timeout: h.timeout,
        start_period: h.start_period,
        start_interval: 0,
        retries: h.retries,
    });
    let Some(request) = request else {
        return Ok(from_image);
    };
    validate(request)?;
    let Some(image) = from_image else {
        return Ok(Some(request.clone()));
    };
    let pick = |mine: i64, theirs: i64| if mine == 0 { theirs } else { mine };
    Ok(Some(HealthOverride {
        test: if request.test.is_empty() {
            image.test
        } else {
            request.test.clone()
        },
        interval: pick(request.interval, image.interval),
        timeout: pick(request.timeout, image.timeout),
        start_period: pick(request.start_period, image.start_period),
        start_interval: pick(request.start_interval, image.start_interval),
        retries: pick(request.retries, image.retries),
    }))
}

fn validate(h: &HealthOverride) -> Result<(), Error> {
    let durations = [
        ("Interval", h.interval),
        ("Timeout", h.timeout),
        ("StartPeriod", h.start_period),
        ("StartInterval", h.start_interval),
    ];
    for (name, nanos) in durations {
        if nanos != 0 && nanos < MINIMUM_NANOS {
            return Err(Error::invalid(format!(
                "{name} in Healthcheck cannot be less than 1ms"
            )));
        }
    }
    if h.retries < 0 {
        return Err(Error::invalid("Retries in Healthcheck cannot be negative"));
    }
    Ok(())
}

fn or_default(nanos: i64, default: Duration) -> Duration {
    match u64::try_from(nanos) {
        Ok(n) if n > 0 => Duration::from_nanos(n),
        _ => default,
    }
}

/// Go's way of printing a duration (`30s`, `1m30s`, `1.5s`, `250ms`), which Docker's messages use.
pub(crate) fn go_duration(d: Duration) -> String {
    let nanos = d.as_nanos();
    match nanos {
        0 => return "0s".to_owned(),
        1..1_000 => return format!("{nanos}ns"),
        1_000..1_000_000 => return format!("{}µs", fraction(nanos, 1_000)),
        1_000_000..1_000_000_000 => return format!("{}ms", fraction(nanos, 1_000_000)),
        _ => {}
    }
    let minute = 60_000_000_000;
    let (hours, minutes) = (nanos / (60 * minute), nanos / minute % 60);
    let seconds = fraction(nanos % minute, 1_000_000_000);
    match (hours, minutes) {
        (0, 0) => format!("{seconds}s"),
        (0, _) => format!("{minutes}m{seconds}s"),
        _ => format!("{hours}h{minutes}m{seconds}s"),
    }
}

fn fraction(value: u128, unit: u128) -> String {
    let (whole, rest) = (value / unit, value % unit);
    if rest == 0 {
        return whole.to_string();
    }
    let width = unit.ilog10() as usize;
    let digits = format!("{rest:0width$}");
    format!("{whole}.{}", digits.trim_end_matches('0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: i64 = 1_000_000_000;

    fn image(test: &[&str]) -> HealthCheck {
        HealthCheck {
            test: test.iter().map(|s| (*s).to_owned()).collect(),
            interval: 10 * SECOND,
            ..HealthCheck::default()
        }
    }

    #[test]
    fn defaults_fill_zeroes() {
        let got = resolve_health(Some(&image(&["CMD", "true"])), None, &mut Vec::new())
            .unwrap()
            .unwrap();
        assert_eq!(got.argv, ["true"]);
        assert_eq!(got.interval, Duration::from_secs(10));
        assert_eq!(got.timeout, Duration::from_secs(30));
        assert_eq!(got.start_period, Duration::ZERO);
        assert_eq!(got.start_interval, Duration::from_secs(5));
        assert_eq!(got.retries, 3);
    }

    #[test]
    fn request_overrides_field_by_field() {
        let request = HealthOverride {
            timeout: 2 * SECOND,
            retries: 7,
            ..HealthOverride::default()
        };
        let got = resolve_health(
            Some(&image(&["CMD-SHELL", "curl -f localhost"])),
            Some(&request),
            &mut Vec::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(got.argv, ["/bin/sh", "-c", "curl -f localhost"]);
        assert_eq!(got.interval, Duration::from_secs(10));
        assert_eq!(got.timeout, Duration::from_secs(2));
        assert_eq!(got.retries, 7);
    }

    #[test]
    fn none_disables_and_unknown_kinds_note() {
        let off = HealthOverride {
            test: vec!["NONE".into()],
            ..HealthOverride::default()
        };
        let mut notes = Vec::new();
        assert_eq!(
            resolve_health(Some(&image(&["CMD", "true"])), Some(&off), &mut notes).unwrap(),
            None
        );
        assert_eq!(resolve_health(None, None, &mut notes).unwrap(), None);
        assert_eq!(
            resolve_health(Some(&image(&[])), None, &mut notes).unwrap(),
            None
        );
        assert!(notes.is_empty());
        assert_eq!(
            resolve_health(Some(&image(&["HTTP", "x"])), None, &mut notes).unwrap(),
            None
        );
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn validation_is_dockers() {
        let bad = |h: HealthOverride| {
            resolve_health(None, Some(&h), &mut Vec::new())
                .unwrap_err()
                .to_string()
        };
        let base = HealthOverride::default;
        assert_eq!(
            bad(HealthOverride {
                interval: 999_999,
                ..base()
            }),
            "Interval in Healthcheck cannot be less than 1ms"
        );
        assert_eq!(
            bad(HealthOverride {
                timeout: -1,
                ..base()
            }),
            "Timeout in Healthcheck cannot be less than 1ms"
        );
        assert_eq!(
            bad(HealthOverride {
                start_period: 5,
                ..base()
            }),
            "StartPeriod in Healthcheck cannot be less than 1ms"
        );
        assert_eq!(
            bad(HealthOverride {
                start_interval: 5,
                ..base()
            }),
            "StartInterval in Healthcheck cannot be less than 1ms"
        );
        assert_eq!(
            bad(HealthOverride {
                retries: -1,
                ..base()
            }),
            "Retries in Healthcheck cannot be negative"
        );
    }

    #[test]
    fn durations_print_as_go_prints_them() {
        for (nanos, want) in [
            (0, "0s"),
            (30 * SECOND, "30s"),
            (90 * SECOND, "1m30s"),
            (3600 * SECOND, "1h0m0s"),
            (1_500_000_000, "1.5s"),
            (250_000_000, "250ms"),
            (1_500, "1.5µs"),
            (7, "7ns"),
        ] {
            assert_eq!(
                go_duration(Duration::from_nanos(nanos.unsigned_abs())),
                want
            );
        }
    }
}
