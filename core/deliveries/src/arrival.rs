use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use mail_parcels::Arrival;

const FAR_APART: i64 = 45;
const LATEST: i64 = 366;
const MAX_SPAN_DAYS: u32 = 90;

pub(crate) type Moments = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

pub fn moments(arrival: &Arrival, sent: DateTime<Utc>) -> Moments {
    let sent = sent.with_timezone(&Local).date_naive();
    let (first, last) = match &arrival.last_day {
        Some(words) => {
            let Some((f, _)) = day_span(&arrival.day, sent) else {
                return (None, None);
            };
            let Some((_, l)) = day_span(words, sent).filter(|(_, last)| *last >= f) else {
                return (None, None);
            };
            (f, l)
        }
        None => {
            let Some(span) = day_span(&arrival.day, sent) else {
                return (None, None);
            };
            span
        }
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

pub(crate) fn end_of(day: &str) -> Option<DateTime<Utc>> {
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    at(day, end_of_day())
}

fn end_of_day() -> NaiveTime {
    NaiveTime::from_hms_opt(23, 59, 59).unwrap_or(NaiveTime::MIN)
}

fn tokenize(words: &str) -> Vec<String> {
    let low = words.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric() || matches!(c, '年' | '月' | '日'))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn add_working_days(mut date: NaiveDate, count: u32) -> Option<NaiveDate> {
    let mut added = 0;
    while added < count {
        date = date.succ_opt()?;
        if !matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
            added += 1;
        }
    }
    Some(date)
}

fn span_count(word: &str) -> Option<u32> {
    if let Ok(n) = word.parse::<u32>() {
        return Some(n);
    }
    match word {
        "one" | "ein" | "eine" | "un" | "une" | "uno" | "een" => Some(1),
        "two" | "zwei" | "deux" | "dos" | "twee" | "due" | "dois" => Some(2),
        "three" | "drei" | "trois" | "tres" | "drie" | "tre" | "três" => Some(3),
        "four" | "vier" | "quatre" | "cuatro" | "quattro" | "quatro" => Some(4),
        "five" | "fünf" | "funf" | "cinq" | "cinco" | "vijf" | "cinque" => Some(5),
        "six" | "sechs" | "seis" | "zes" | "sei" => Some(6),
        "seven" | "sieben" | "sept" | "siete" | "zeven" | "sette" | "sete" => Some(7),
        "eight" | "acht" | "huit" | "ocho" | "otto" | "oito" => Some(8),
        "nine" | "neun" | "neuf" | "nueve" | "negen" | "nove" => Some(9),
        "ten" | "zehn" | "dix" | "diez" | "tien" | "dieci" | "dez" => Some(10),
        _ => None,
    }
}

fn day_span(words: &str, sent: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let tokens = tokenize(words);
    let has = |wanted: &[&str]| tokens.iter().any(|word| wanted.contains(&word.as_str()));
    let has_prefix = |prefixes: &[&str]| {
        tokens
            .iter()
            .any(|word| prefixes.iter().any(|prefix| word.starts_with(prefix)))
    };

    if has(&[
        "today", "tonight", "heute", "aujourd", "hoy", "vandaag", "oggi", "hoje", "本日", "今日",
    ]) {
        return Some((sent, sent));
    }
    if has(&[
        "tomorrow", "morgen", "demain", "mañana", "manana", "domani", "amanhã", "amanha", "明日",
    ]) {
        let next = sent.succ_opt()?;
        return Some((next, next));
    }

    let is_week = has_prefix(&["week", "woche", "semain", "seman", "weken", "settiman"]);
    let is_day_unit = has(&[
        "day", "days", "tage", "tagen", "tag", "jour", "jours", "día", "días", "dia", "dias",
        "dag", "dagen", "giorno", "giorni",
    ]) || has_prefix(&["werktag", "werkdag"]);

    if is_week || is_day_unit {
        let working = has(&[
            "working", "business", "ouvrés", "ouvres", "hábiles", "habiles",
        ]) || has_prefix(&["werktag", "werkdag", "lavorativ", "útei", "utei"]);
        if has(&[
            "next",
            "nächsten",
            "nachsten",
            "prochain",
            "volgende",
            "próximo",
            "proximo",
        ]) {
            let next = sent.succ_opt()?;
            let found = next
                .iter_days()
                .find(|d| !working || !matches!(d.weekday(), Weekday::Sat | Weekday::Sun))?;
            return Some((found, found));
        }
        let counts: Vec<u32> = tokens.iter().filter_map(|w| span_count(w)).collect();
        let (min_n, max_n) = match counts.as_slice() {
            [n] if *n > 0 => (*n, *n),
            [lo, hi] if *lo > 0 && *hi >= *lo => (*lo, *hi),
            _ => return None,
        };
        let scale = if is_week { 7 } else { 1 };
        let lo_days = min_n.checked_mul(scale)?;
        let hi_days = max_n.checked_mul(scale)?;
        if hi_days > MAX_SPAN_DAYS {
            return None;
        }
        let (first, last) = if working && !is_week {
            (
                add_working_days(sent, lo_days)?,
                add_working_days(sent, hi_days)?,
            )
        } else {
            (
                sent.checked_add_days(Days::new(u64::from(lo_days)))?,
                sent.checked_add_days(Days::new(u64::from(hi_days)))?,
            )
        };
        return Some((first, last));
    }

    let exact = day(&tokens, sent)?;
    Some((exact, exact))
}

fn day(words: &[String], sent: NaiveDate) -> Option<NaiveDate> {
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
    let digits = ["st", "nd", "rd", "th", "er"]
        .iter()
        .find_map(|end| word.strip_suffix(end))
        .unwrap_or(word);
    digits.parse().ok()
}

fn month(word: &str) -> Option<u32> {
    if word.starts_with("mard") || word.starts_with("mart") || word.starts_with("maand") {
        return None;
    }
    const TABLE: &[(u32, &[&str])] = &[
        (1, &["jan", "ene", "gen"]),
        (2, &["feb", "fév", "fev"]),
        (3, &["mar", "mär", "maar"]),
        (4, &["apr", "avr", "abr"]),
        (5, &["may", "mai", "mag", "mei"]),
        (6, &["jun", "jui", "giu"]),
        (7, &["jul", "lug"]),
        (8, &["aug", "aoû", "aou", "ago"]),
        (9, &["sep", "set"]),
        (10, &["oct", "okt", "out", "ott"]),
        (11, &["nov"]),
        (12, &["dec", "déc", "dez", "dic"]),
    ];
    if word.starts_with("juil") {
        return Some(7);
    }
    for (num, prefixes) in TABLE {
        if prefixes.iter().any(|p| word.starts_with(p)) {
            return Some(*num);
        }
    }
    None
}

fn weekday(word: &str) -> Option<Weekday> {
    const TABLE: &[(Weekday, &[&str])] = &[
        (Weekday::Mon, &["mon", "lun", "maan"]),
        (Weekday::Tue, &["tue", "dien", "mard", "mart", "din"]),
        (Weekday::Wed, &["wed", "mitt", "mer", "mié", "mie", "woen"]),
        (Weekday::Thu, &["thu", "donn", "jeu", "jue", "dond", "gio"]),
        (Weekday::Fri, &["fri", "frei", "ven", "vie", "vrij"]),
        (Weekday::Sat, &["sat", "sams", "sam", "sáb", "sab", "zat"]),
        (Weekday::Sun, &["sun", "sonn", "dim", "dom", "zon"]),
    ];
    for (wd, prefixes) in TABLE {
        if prefixes.iter().any(|p| word.starts_with(p)) {
            return Some(*wd);
        }
    }
    None
}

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
            ("morgen", "2026-03-13"),
            ("demain", "2026-03-13"),
            ("heute", "2026-03-12"),
            ("16 mars 2026", "2026-03-16"),
            ("16. März 2026", "2026-03-16"),
            ("2026年3月16日", "2026-03-16"),
            ("Donnerstag", "2026-03-12"),
            ("vendredi", "2026-03-13"),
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
    fn working_day_and_calendar_day_spans_resolve_to_a_window() {
        assert_eq!(
            read("3-5 working days", "", "", ""),
            ("2026-03-17 00:00".into(), "2026-03-19 23:59".into())
        );
        assert_eq!(
            read("3-4 working days", "", "", "10pm"),
            ("2026-03-17 00:00".into(), "2026-03-18 22:00".into())
        );
        assert_eq!(
            read("in 2 days", "", "", ""),
            (String::new(), "2026-03-14 23:59".into())
        );
        assert_eq!(
            read("3-5 Werktage", "", "", ""),
            ("2026-03-17 00:00".into(), "2026-03-19 23:59".into())
        );
    }

    #[test]
    fn a_date_after_the_end_of_the_year_is_in_the_next_year() {
        let sent = NaiveDate::from_ymd_opt(2026, 12, 30).expect("a valid day");
        let next = NaiveDate::from_ymd_opt(2027, 1, 2);
        assert_eq!(day_span("2 January", sent), next.map(|d| (d, d)));
        let friday = NaiveDate::from_ymd_opt(2026, 3, 13).expect("a valid day");
        assert_eq!(
            day_span("next working day", friday),
            NaiveDate::from_ymd_opt(2026, 3, 16).map(|d| (d, d))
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
    fn a_span_of_days_has_two_ends_and_reversed_spans_return_none() {
        let wanted = ("2026-03-13 00:00".into(), "2026-03-16 23:59".into());
        assert_eq!(read("Fri, 13 Mar", "Mon, 16 Mar", "", ""), wanted);
        assert_eq!(
            read("16 March", "13 March", "", ""),
            (String::new(), String::new())
        );
    }

    #[test]
    fn dutch_and_french_weekdays_do_not_collide_with_march() {
        assert_eq!(
            read("maandag 16 november 2026", "", "", ""),
            (String::new(), "2026-11-16 23:59".into())
        );
        assert_eq!(
            read("mardi 16 mars 2026", "", "", ""),
            (String::new(), "2026-03-16 23:59".into())
        );
        assert_eq!(
            read("16 maart 2026", "", "", ""),
            (String::new(), "2026-03-16 23:59".into())
        );
    }
}
