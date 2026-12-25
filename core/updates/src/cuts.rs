//! Digest cuts: the fixed times a day the briefing is gathered, 08:00 and
//! 16:30 by default, one to four (blueprint 22, Notices' rhythm). A cut
//! is a stable set: everything that arrived by the cut and wasn't let go.
//! Mail after the latest cut waits in the "since" section.

use chrono::{DateTime, Datelike, Duration, NaiveTime, TimeZone, Timelike, Utc, Weekday};

/// The default cuts, local time.
pub const DEFAULT_CUTS: [&str; 2] = ["08:00", "16:30"];
pub const MAX_CUTS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutError(pub String);

impl std::fmt::Display for CutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CutError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cuts(Vec<NaiveTime>);

impl Default for Cuts {
    fn default() -> Self {
        Self::parse(&DEFAULT_CUTS.map(str::to_string)).unwrap_or_else(|_| Self(Vec::new()))
    }
}

/// Where the clock sits between cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutWindow {
    pub at: DateTime<Utc>,
    pub previous: DateTime<Utc>,
    pub next: DateTime<Utc>,
}

impl Cuts {
    pub fn parse(values: &[String]) -> Result<Self, CutError> {
        if values.is_empty() || values.len() > MAX_CUTS {
            return Err(CutError(format!(
                "notices.cuts takes 1 to {MAX_CUTS} times, like [\"08:00\", \"16:30\"]; got {}",
                values.len()
            )));
        }
        let mut times = Vec::with_capacity(values.len());
        for value in values {
            let time = NaiveTime::parse_from_str(value.trim(), "%H:%M").map_err(|_| {
                CutError(format!(
                    "notices.cuts: \"{value}\" is not a time like 08:00"
                ))
            })?;
            if times.contains(&time) {
                return Err(CutError(format!("notices.cuts: {value} is listed twice")));
            }
            times.push(time);
        }
        times.sort_unstable();
        Ok(Self(times))
    }

    pub fn labels(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|t| t.format("%H:%M").to_string())
            .collect()
    }

    fn instants<Tz: TimeZone>(
        &self,
        now: DateTime<Utc>,
        tz: &Tz,
        days_back: i64,
    ) -> Vec<DateTime<Utc>> {
        let today = now.with_timezone(tz).date_naive();
        let mut out = Vec::new();
        for offset in -days_back..=1 {
            let Some(day) = today.checked_add_signed(Duration::days(offset)) else {
                continue;
            };
            for time in &self.0 {
                let local = day.and_time(*time);
                let at = tz.from_local_datetime(&local).earliest().or_else(|| {
                    tz.from_local_datetime(&(local + Duration::hours(1)))
                        .earliest()
                });
                if let Some(at) = at {
                    out.push(at.with_timezone(&Utc));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn window<Tz: TimeZone>(&self, now: DateTime<Utc>, tz: &Tz) -> CutWindow {
        let instants = self.instants(now, tz, 2);
        let latest = instants.iter().rposition(|at| *at <= now);
        match latest {
            Some(index) => CutWindow {
                at: instants[index],
                previous: index
                    .checked_sub(1)
                    .map_or_else(|| instants[index] - Duration::days(1), |i| instants[i]),
                next: instants
                    .get(index + 1)
                    .copied()
                    .unwrap_or_else(|| instants[index] + Duration::days(1)),
            },
            None => CutWindow {
                at: now,
                previous: now - Duration::days(1),
                next: now + Duration::days(1),
            },
        }
    }
}

pub fn digest_title<Tz: TimeZone>(cut: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String {
    let local = cut.with_timezone(tz);
    let part = match local.hour() {
        0..=11 => "morning",
        12..=16 => "afternoon",
        _ => "evening",
    };
    let today = now.with_timezone(tz).date_naive();
    let day = local.date_naive();
    if day == today {
        if part == "evening" {
            "This evening's digest".to_string()
        } else {
            format!("This {part}'s digest")
        }
    } else if today.pred_opt() == Some(day) {
        format!("Yesterday {part}'s digest")
    } else {
        let weekday = match local.weekday() {
            Weekday::Mon => "Monday",
            Weekday::Tue => "Tuesday",
            Weekday::Wed => "Wednesday",
            Weekday::Thu => "Thursday",
            Weekday::Fri => "Friday",
            Weekday::Sat => "Saturday",
            Weekday::Sun => "Sunday",
        };
        format!("{weekday} {part}'s digest")
    }
}

pub fn time_label<Tz: TimeZone>(at: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    at.with_timezone(tz).format("%H:%M").to_string()
}

pub fn day_time_label<Tz: TimeZone>(at: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let time = time_label(at, tz);
    let day = at.with_timezone(tz).date_naive();
    let today = now.with_timezone(tz).date_naive();
    match (day - today).num_days() {
        0 => time,
        1 => format!("{time} tomorrow"),
        -1 => format!("{time} yesterday"),
        2..=6 | -6..=-2 => format!("{time} on {}", day.format("%A")),
        _ => format!("{time} on {}", day.format("%-d %B")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn utc() -> FixedOffset {
        FixedOffset::east_opt(0).unwrap()
    }

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, day, hour, minute, 0)
            .unwrap()
    }

    #[test]
    fn a_digest_time_names_its_day_unless_it_is_today() {
        let tz = utc();
        let now = at(14, 23, 20);
        assert_eq!(day_time_label(at(14, 23, 15), now, &tz), "23:15");
        assert_eq!(day_time_label(at(15, 23, 15), now, &tz), "23:15 tomorrow");
        assert_eq!(day_time_label(at(13, 23, 15), now, &tz), "23:15 yesterday");
        assert_eq!(day_time_label(at(12, 8, 0), now, &tz), "08:00 on Monday");
        assert_eq!(day_time_label(at(1, 8, 0), now, &tz), "08:00 on 1 October");
    }

    #[test]
    fn the_window_is_the_latest_cut_its_previous_and_the_next() {
        let cuts = Cuts::default();
        let noon = cuts.window(at(7, 12, 0), &utc());
        assert_eq!(noon.at, at(7, 8, 0));
        assert_eq!(noon.previous, at(6, 16, 30));
        assert_eq!(noon.next, at(7, 16, 30));
        let early = cuts.window(at(7, 6, 0), &utc());
        assert_eq!(early.at, at(6, 16, 30));
        assert_eq!(early.next, at(7, 8, 0));
        assert_eq!(cuts.window(at(7, 16, 30), &utc()).at, at(7, 16, 30));
        let one = Cuts::parse(&["09:00".into()])
            .unwrap()
            .window(at(7, 12, 0), &utc());
        assert_eq!(
            (one.previous, one.at, one.next),
            (at(6, 9, 0), at(7, 9, 0), at(8, 9, 0))
        );
    }
}
