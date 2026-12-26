use super::*;
use chrono::TimeZone;
use mxr_core::id::AccountId;

fn record(
    id: &str,
    kind: &str,
    issuer: &str,
    title: &str,
    reference: Option<&str>,
    place: Option<&str>,
    year: i32,
) -> ArchiveRecord {
    let at = Utc
        .with_ymd_and_hms(year, 3, 3, 12, 0, 0)
        .single()
        .expect("time");
    ArchiveRecord {
        id: id.to_string(),
        account_id: AccountId::new(),
        dedup_key: id.to_string(),
        kind: kind.to_string(),
        issuer: Some(issuer.to_string()),
        issuer_key: Some(issuer.to_lowercase()),
        title: Some(title.to_string()),
        reference: reference.map(str::to_string),
        amount_minor: Some(1000),
        currency: Some("GBP".to_string()),
        issued_at: Some(at),
        span_start: None,
        span_end: None,
        place: place.map(str::to_string),
        delivered_at: None,
        return_by: None,
        warranty_until: None,
        valid_until: None,
        checked: true,
        group_id: None,
        origin: "schema".to_string(),
        reason: String::new(),
        thread_id: None,
        last_message_at: Some(at),
        rules_version: 1,
        dismissed_at: None,
        created_at: at,
        updated_at: at,
    }
}

fn ids(query: &str, records: &[ArchiveRecord], groups: &[Option<&str>]) -> Vec<String> {
    let candidates: Vec<Candidate<'_>> = records
        .iter()
        .zip(groups)
        .map(|(record, group)| Candidate {
            record,
            group_title: *group,
        })
        .collect();
    rank(&parse(query), &candidates)
        .into_iter()
        .map(|ranked| records[ranked.index].id.clone())
        .collect()
}

#[test]
fn lisbon_booking_ref_finds_the_flight_by_its_place_and_trip() {
    let records = [
        record(
            "flight",
            "booking",
            "TAP Air Portugal",
            "LHR -> LIS TP1357",
            Some("K7QX2M"),
            Some("Lisbon"),
            2025,
        ),
        record(
            "porto",
            "booking",
            "Airbnb",
            "Porto, 2 nights",
            Some("HMX8"),
            Some("Porto"),
            2025,
        ),
        record(
            "dell",
            "order",
            "Dell",
            "XPS 14 laptop",
            Some("402-118"),
            None,
            2025,
        ),
    ];
    let got = ids(
        "lisbon booking ref",
        &records,
        &[Some("Lisbon, June 2025"), None, None],
    );
    assert_eq!(got, vec!["flight"]);
}

#[test]
fn every_word_must_match_a_field_and_issuers_beat_titles() {
    let records = [
        record(
            "dell",
            "order",
            "Dell",
            "XPS 14 laptop",
            Some("402-118"),
            None,
            2025,
        ),
        record(
            "case",
            "order",
            "Amazon",
            "Dell laptop case",
            Some("204-77"),
            None,
            2025,
        ),
    ];
    assert_eq!(
        ids("dell laptop", &records, &[None, None]),
        vec!["dell", "case"]
    );
    assert!(ids("dell monitor", &records, &[None, None]).is_empty());
    assert_eq!(ids("402-118", &records, &[None, None]), vec!["dell"]);
}

#[test]
fn a_year_and_a_kind_narrow_the_answer() {
    let records = [
        record(
            "old",
            "statement",
            "Octopus Energy",
            "Bill, Feb",
            None,
            None,
            2024,
        ),
        record(
            "new",
            "statement",
            "Octopus Energy",
            "Bill, Feb",
            None,
            None,
            2025,
        ),
        record(
            "tap",
            "booking",
            "Octopus Travel",
            "Hotel",
            Some("X12345"),
            None,
            2025,
        ),
    ];
    assert_eq!(
        ids("octopus bill 2024", &records, &[None, None, None]),
        vec!["old"]
    );
    assert_eq!(
        ids("octopus bill", &records, &[None, None, None]),
        vec!["new", "old"]
    );
    assert!(ids("", &records, &[None, None, None]).is_empty());
}

fn mode_of(query: &str, records: &[ArchiveRecord]) -> Mode {
    let candidates: Vec<Candidate<'_>> = records
        .iter()
        .map(|record| Candidate {
            record,
            group_title: None,
        })
        .collect();
    let parsed = parse(query);
    mode(&parsed, &rank(&parsed, &candidates))
}

fn anthropic(id: &str, title: &str, year: i32) -> ArchiveRecord {
    record(id, "invoice", "Anthropic", title, None, None, year)
}

#[test]
fn a_query_that_asks_for_a_field_is_an_answer_however_many_match() {
    let records = [
        anthropic("a1", "Claude Pro, March", 2025),
        anthropic("a2", "Claude Pro, April", 2025),
    ];
    assert_eq!(mode_of("how much was anthropic", &records), Mode::Answer);
    assert_eq!(mode_of("anthropic invoice pdf", &records), Mode::Answer);
    assert_eq!(mode_of("anthropic reference", &records), Mode::Answer);
}

#[test]
fn a_hotel_search_finds_hotels_by_name_or_type_and_no_flight() {
    let mut stay = record(
        "stay",
        "booking",
        "Casa Azul",
        "Two nights",
        None,
        None,
        2026,
    );
    stay.reason = "hotel booking".into();
    let mut flight = record("flight", "booking", "TAP", "LHR -> LIS", None, None, 2026);
    flight.reason = "flight booking".into();
    let bill = record("bill", "invoice", "Harbor Hotels", "Bill", None, None, 2026);
    let museum = record("museum", "ticket", "Oceanario", "Entry", None, None, 2026);
    let records = [stay, flight, bill, museum];
    let mut found = ids("hotel", &records, &[None, None, None, None]);
    found.sort();
    assert_eq!(found, vec!["bill", "stay"]);
    assert_eq!(
        ids("flights", &records, &[None, None, None, None]),
        vec!["flight"]
    );
}

#[test]
fn a_hotel_search_with_no_hotel_shows_the_bookings() {
    let booking = record(
        "booking",
        "booking",
        "Casa Azul",
        "Two nights",
        None,
        None,
        2026,
    );
    let receipt = record("receipt", "receipt", "Dell", "Laptop", None, None, 2026);
    assert_eq!(
        ids("hotel", &[booking, receipt], &[None, None]),
        vec!["booking"]
    );
}

#[test]
fn a_word_for_a_kind_also_finds_a_record_with_that_word_in_its_title() {
    let booking = record(
        "stay",
        "booking",
        "Casa Azul",
        "Two nights",
        None,
        None,
        2026,
    );
    let filed_as_receipt = record(
        "table",
        "receipt",
        "Osteria",
        "Reservation MXR-57514",
        None,
        None,
        2026,
    );
    let laptop = record("laptop", "receipt", "Dell", "Laptop", None, None, 2026);
    let records = [booking, filed_as_receipt, laptop];
    for query in ["reservation", "reservations"] {
        let mut found = ids(query, &records, &[None, None, None]);
        found.sort();
        assert_eq!(found, vec!["stay", "table"], "{query}");
    }
}
