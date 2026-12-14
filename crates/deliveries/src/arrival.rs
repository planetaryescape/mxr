//! Turns the words that an email uses for the arrival into moments.
//!
//! An arrival is never before the day the email was sent, and a day that has
//! two readings gives nothing. The parser for reminders in `mxr-core` reads a
//! named day as the next one after today, which is wrong here: "Thursday" in an
//! email of that Thursday is the same day.

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use mail_parcels::Arrival;

/// Two readings of "03/04" this many days apart or more are not in doubt: the
/// nearer one is meant.
const FAR_APART: i64 = 45;
const LATEST: i64 = 366;

pub(crate) type Moments = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// The first and the last moment that the words give, or nothing when they
/// name no certain day.
pub(crate) fn moments(arrival: &Arrival, sent: DateTime<Utc>) -> Moments {
    let sent = sent.with_timezone(&Local).date_naive();
    let Some(first) = day(&arrival.day, sent) else {
        return (None, None);
    };
    let last = match &arrival.last_day {
        Some(words) => match day(words, sent).filter(|last| *last >= first) {
            Some(last) => last,
            None => return (None, None),
        },
        None => first,
    };
    let (from, until) = hours(arrival.from.as_deref(), arrival.until.as_deref());
    let until = until.filter(|until| first < last || from.is_none_or(|from| *until >= from));
    let start = match from {
        Some(from) => at(first, from),
        None if first < last => at(first, NaiveTime::MIN),
        None => None,
    };
    (start, at(last, until.unwrap_or_else(end_of_day)))
}

fn at(day: NaiveDate, time: NaiveTime) -> Option<DateTime<Utc>> {
    let moment = Local.from_local_datetime(&day.and_time(time)).earliest()?;
    Some(moment.with_timezone(&Utc))
}

/// The last moment, where the reader is, of a day such as "2026-05-12".
pub(crate) fn end_of(day: &str) -> Option<DateTime<Utc>> {
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    at(day, end_of_day())
}

fn end_of_day() -> NaiveTime {
    NaiveTime::from_hms_opt(23, 59, 59).unwrap_or(NaiveTime::MIN)
}

fn day(words: &str, sent: NaiveDate) -> Option<NaiveDate> {
    let low = words.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let has = |wanted: &[&str]| words.iter().any(|word| wanted.contains(word));
    if has(&["today", "tonight"]) {
        return Some(sent);
    }
    if has(&["tomorrow"]) {
        return sent.succ_opt();
    }
    if has(&["day", "days", "week", "weeks"]) {
        let next = has(&["next"]).then(|| sent.succ_opt()).flatten()?;
        let working = has(&["working", "business"]);
        return next
            .iter_days()
            .find(|day| !working || !matches!(day.weekday(), Weekday::Sat | Weekday::Sun));
    }
    let weekday = words.iter().find_map(|word| weekday(word));
    let month = words.iter().find_map(|word| month(word));
    let numbers: Vec<u32> = words.iter().filter_map(|word| number(word)).collect();
    let readings = match (month, numbers.as_slice()) {
        (Some(month), [day, year @ ..]) => vec![(year.first().copied(), month, *day)],
        (None, [year, month, day]) if *year >= 1000 => vec![(Some(*year), *month, *day)],
        (None, [day, month, year @ ..]) => {
            let year = year.first().copied();
            vec![(year, *month, *day), (year, *day, *month)]
        }
        (None, []) => {
            let ahead = weekday?.days_since(sent.weekday());
            return sent.checked_add_days(Days::new(ahead.into()));
        }
        _ => return None,
    };
    let mut days: Vec<NaiveDate> = readings
        .into_iter()
        .filter_map(|(year, month, day)| dated(year, month, day, sent))
        .filter(|day| (0..=LATEST).contains(&(*day - sent).num_days()))
        .collect();
    if days.iter().any(|day| Some(day.weekday()) == weekday) {
        days.retain(|day| Some(day.weekday()) == weekday);
    }
    days.sort_unstable();
    days.dedup();
    match days.as_slice() {
        [day] => Some(*day),
        [near, far] if (*far - *near).num_days() >= FAR_APART => Some(*near),
        _ => None,
    }
}

/// A date without a year is the one nearest to the day the email was sent.
fn dated(year: Option<u32>, month: u32, day: u32, sent: NaiveDate) -> Option<NaiveDate> {
    if let Some(year) = year {
        let year = if year < 100 { 2000 + year } else { year };
        return NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day);
    }
    (sent.year() - 1..=sent.year() + 1)
        .filter_map(|year| NaiveDate::from_ymd_opt(year, month, day))
        .min_by_key(|day| (*day - sent).num_days().abs())
}

fn number(word: &str) -> Option<u32> {
    let digits = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|end| word.strip_suffix(end))
        .unwrap_or(word);
    digits.parse().ok()
}

fn month(word: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let place = MONTHS.iter().position(|month| word.starts_with(month))?;
    u32::try_from(place + 1).ok()
}

fn weekday(word: &str) -> Option<Weekday> {
    let short = word.get(..3)?;
    short.parse().ok()
}

/// The two ends of a window. The first end of "2 - 4pm" takes the half of the
/// day from the last one.
fn hours(from: Option<&str>, until: Option<&str>) -> (Option<NaiveTime>, Option<NaiveTime>) {
    let (from, until) = (from.and_then(clock), until.and_then(clock));
    let borrowed = match (from, until) {
        (Some((hour, _, None)), Some((last, _, Some(half)))) if hour <= 12 => {
            Some(if hour % 12 <= last % 12 {
                half
            } else {
                Half::Morning
            })
        }
        _ => None,
    };
    let time = |(hour, minute, half): (u32, u32, Option<Half>)| {
        let hour = match half {
            Some(Half::Morning) => hour % 12,
            Some(Half::Afternoon) => hour % 12 + 12,
            None => hour,
        };
        NaiveTime::from_hms_opt(hour, minute, 0)
    };
    (
        from.and_then(|(hour, minute, half)| time((hour, minute, half.or(borrowed)))),
        until.and_then(time),
    )
}

#[derive(Clone, Copy)]
enum Half {
    Morning,
    Afternoon,
}

fn clock(words: &str) -> Option<(u32, u32, Option<Half>)> {
    let low = words.to_lowercase();
    let mut numbers = low
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty());
    let hour = numbers.next()?.parse().ok()?;
    let minute = numbers.next().map_or(Some(0), |part| part.parse().ok())?;
    let half = if low.contains('p') {
        Some(Half::Afternoon)
    } else if low.contains('a') {
        Some(Half::Morning)
    } else {
        None
    };
    Some((hour, minute, half))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENT: &str = "Thursday 2026-03-12";

    fn sent() -> DateTime<Utc> {
        Local
            .with_ymd_and_hms(2026, 3, 12, 10, 0, 0)
            .single()
            .expect("a valid moment")
            .with_timezone(&Utc)
    }

    fn shown(moment: Option<DateTime<Utc>>) -> String {
        moment.map_or_else(String::new, |moment| {
            moment
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
    }

    fn read(day: &str, last_day: &str, from: &str, until: &str) -> (String, String) {
        let some = |words: &str| (!words.is_empty()).then(|| words.to_owned());
        let (from, until) = moments(
            &Arrival {
                day: day.to_owned(),
                last_day: some(last_day),
                from: some(from),
                until: some(until),
            },
            sent(),
        );
        (shown(from), shown(until))
    }

    #[test]
    fn a_day_is_read_from_the_day_the_email_was_sent() {
        for (words, wanted) in [
            ("today", "2026-03-12"),
            ("tomorrow", "2026-03-13"),
            ("Thursday", "2026-03-12"),
            ("Sat.", "2026-03-14"),
            ("Thursday 12 March", "2026-03-12"),
            ("Monday, March 16th", "2026-03-16"),
            ("18. March 2026", "2026-03-18"),
            ("2026-03-18", "2026-03-18"),
            ("18/03/2026", "2026-03-18"),
            ("03/18/26", "2026-03-18"),
            ("13.3", "2026-03-13"),
            ("14/03", "2026-03-14"),
            ("12/03/2026", "2026-03-12"),
            ("Fri, 03/04/2026", "2026-04-03"),
            ("2 January", ""),
            ("7 March", ""),
            ("04/05/2026", ""),
            ("3-5 working days", ""),
            ("31 February", ""),
            ("next day", "2026-03-13"),
        ] {
            let (_, until) = read(words, "", "", "");
            let wanted = if wanted.is_empty() {
                String::new()
            } else {
                format!("{wanted} 23:59")
            };
            assert_eq!(until, wanted, "{words} in an email of {SENT}");
        }
    }

    #[test]
    fn a_date_after_the_end_of_the_year_is_in_the_next_year() {
        let sent = NaiveDate::from_ymd_opt(2026, 12, 30).expect("a valid day");
        let next = NaiveDate::from_ymd_opt(2027, 1, 2);
        assert_eq!(day("2 January", sent), next);
        let friday = NaiveDate::from_ymd_opt(2026, 3, 13).expect("a valid day");
        assert_eq!(
            day("next working day", friday),
            NaiveDate::from_ymd_opt(2026, 3, 16)
        );
    }

    #[test]
    fn hours_are_read_in_every_form() {
        for (from, until, wanted) in [
            ("10:30", "14:30", ("10:30", "14:30")),
            ("10.30", "2.30 p.m.", ("10:30", "14:30")),
            ("2", "4pm", ("14:00", "16:00")),
            ("11am", "1 PM", ("11:00", "13:00")),
            ("12pm", "12:45pm", ("12:00", "12:45")),
            ("10pm", "2am", ("22:00", "23:59")),
            ("99:30", "14:00", ("", "14:00")),
        ] {
            let on = |time: &str| {
                if time.is_empty() {
                    String::new()
                } else {
                    format!("2026-03-13 {time}")
                }
            };
            assert_eq!(
                read("tomorrow", "", from, until),
                (on(wanted.0), on(wanted.1)),
                "{from} to {until}"
            );
        }
    }

    #[test]
    fn a_span_of_days_has_two_ends_and_hours_without_a_day_have_none() {
        let wanted = ("2026-03-13 00:00".into(), "2026-03-16 23:59".into());
        assert_eq!(read("Fri, 13 Mar", "Mon, 16 Mar", "", ""), wanted);
        assert_eq!(
            read("3-5 working days", "", "", "10pm"),
            (String::new(), String::new())
        );
        assert_eq!(
            read("16 March", "13 March", "", ""),
            (String::new(), String::new())
        );
    }
}
