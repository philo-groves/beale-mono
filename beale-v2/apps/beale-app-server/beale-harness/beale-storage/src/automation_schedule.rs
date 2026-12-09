//! UTC five-field cron schedules for independently created automation jobs.
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Datelike, Timelike, Utc};

#[derive(Clone, Debug)]
struct Field {
    allowed: Vec<bool>,
    wildcard: bool,
}

impl Field {
    fn parse(source: &str, min: u32, max: u32, sunday: bool) -> Result<Self> {
        ensure!(
            !source.is_empty() && source.len() <= 64,
            "invalid cron field"
        );
        let mut allowed = vec![false; (max + 1) as usize];
        let wildcard = source == "*";
        for part in source.split(',') {
            let (base, step) = match part.split_once('/') {
                Some((base, step)) => {
                    let step: u32 = step.parse().context("invalid cron step")?;
                    ensure!(step > 0 && step <= max - min + 1, "invalid cron step");
                    (base, step)
                }
                None => (part, 1),
            };
            let (start, end) = if base == "*" {
                (min, max)
            } else if let Some((start, end)) = base.split_once('-') {
                (
                    start.parse().context("invalid cron range")?,
                    end.parse().context("invalid cron range")?,
                )
            } else {
                let value = base.parse().context("invalid cron value")?;
                (value, value)
            };
            ensure!(
                start >= min && end <= max && start <= end,
                "cron field out of range"
            );
            for value in (start..=end).step_by(step as usize) {
                allowed[if sunday && value == 7 { 0 } else { value } as usize] = true;
            }
        }
        ensure!(allowed.iter().any(|value| *value), "empty cron field");
        Ok(Self { allowed, wildcard })
    }

    fn has(&self, value: u32) -> bool {
        self.allowed.get(value as usize).copied().unwrap_or(false)
    }
}

/// Finds the next minute strictly after `after_ms`. Day and weekday fields
/// follow standard cron OR behavior when both are restricted.
pub fn next(schedule: &str, after_ms: i64) -> Result<i64> {
    if let Some(timestamp) = schedule.strip_prefix("at:") {
        let at = DateTime::parse_from_rfc3339(timestamp)
            .context("one-time schedules need an ISO date with a time-zone offset")?
            .timestamp_millis();
        ensure!(at > after_ms, "scheduled time must be in the future");
        return Ok(at);
    }
    let fields: Vec<_> = schedule.split_whitespace().collect();
    ensure!(fields.len() == 5, "schedule requires five cron fields");
    let minute = Field::parse(fields[0], 0, 59, false)?;
    let hour = Field::parse(fields[1], 0, 23, false)?;
    let day = Field::parse(fields[2], 1, 31, false)?;
    let month = Field::parse(fields[3], 1, 12, false)?;
    let weekday = Field::parse(fields[4], 0, 7, true)?;
    let start = after_ms
        .div_euclid(60_000)
        .checked_add(1)
        .context("schedule time overflow")?;
    for offset in 0..(4 * 366 * 24 * 60) {
        let at_ms = start
            .checked_add(offset)
            .and_then(|value| value.checked_mul(60_000))
            .context("schedule time overflow")?;
        let date =
            DateTime::<Utc>::from_timestamp_millis(at_ms).context("invalid schedule time")?;
        let day_match = match (day.wildcard, weekday.wildcard) {
            (false, false) => {
                day.has(date.day()) || weekday.has(date.weekday().num_days_from_sunday())
            }
            _ => day.has(date.day()) && weekday.has(date.weekday().num_days_from_sunday()),
        };
        if minute.has(date.minute())
            && hour.has(date.hour())
            && month.has(date.month())
            && day_match
        {
            return Ok(at_ms);
        }
    }
    bail!("schedule has no occurrence in the next four years")
}

#[cfg(test)]
mod tests {
    use super::next;

    #[test]
    fn cron_handles_steps_and_weekdays() {
        // 2026-01-01 is Thursday; the next Monday is January 5.
        assert_eq!(
            next("*/15 9-10 * * 1-5", 1_767_225_600_000).unwrap(),
            1_767_258_000_000
        );
        assert!(next("0 25 * * *", 1_767_225_600_000).is_err());
    }

    #[test]
    fn one_time_schedule_requires_explicit_offset() {
        let at = 1_800_000_000_000;
        let schedule = format!(
            "at:{}",
            chrono::DateTime::from_timestamp_millis(at)
                .unwrap()
                .to_rfc3339()
        );
        assert_eq!(next(&schedule, at - 1).unwrap(), at);
        assert!(next(&schedule, at).is_err());
        assert!(next("at:2026-12-10T09:00:00", 0).is_err());
    }
}
