use crate::bare;
use aho_corasick::{AhoCorasick, AhoCorasickKind};
use mail_signs::is_unspaced;
use std::sync::LazyLock;

const COURIERS: &[(&str, &[&str])] = &[
    ("Royal Mail", &["royal mail", "royalmail"]),
    ("Parcelforce", &["parcel force", "parcelforce"]),
    ("Evri", &["evri", "hermes"]),
    ("DPD", &["dpd"]),
    ("Yodel", &["yodel"]),
    ("InPost", &["in post", "inpost"]),
    ("UPS", &["ups"]),
    ("FedEx", &["fed ex", "fedex"]),
    ("DHL", &["dhl"]),
    ("USPS", &["usps", "us postal service"]),
    ("Amazon", &["amazon logistics", "amazon shipping"]),
    ("GLS", &["gls"]),
    ("PostNord", &["post nord", "postnord"]),
    ("PostNL", &["post nl", "postnl"]),
    ("Bpost", &["bpost"]),
    ("Deutsche Post", &["deutsche post"]),
    ("La Poste", &["la poste", "colissimo"]),
    ("Chronopost", &["chronopost"]),
    ("Mondial Relay", &["mondial relay"]),
    ("Correos", &["correos"]),
    ("Correios", &["correios"]),
    ("CTT", &["ctt"]),
    ("Poste Italiane", &["poste italiane"]),
    ("BRT", &["brt", "bartolini"]),
    ("Swiss Post", &["swiss post", "die post"]),
    ("An Post", &["an post"]),
    ("Australia Post", &["australia post", "auspost"]),
    ("NZ Post", &["nz post"]),
    ("Canada Post", &["canada post", "postes canada"]),
    ("Purolator", &["purolator"]),
    ("OnTrac", &["ontrac"]),
    ("LaserShip", &["lasership"]),
    ("TNT", &["tnt"]),
    ("Aramex", &["aramex"]),
    ("The Courier Guy", &["the courier guy"]),
    ("Dawn Wing", &["dawn wing", "dawnwing"]),
    ("PEP Paxi", &["paxi"]),
    ("SAPO", &["sapo", "south african post office"]),
    ("Yamato", &["yamato", "ヤマト"]),
    ("Sagawa", &["sagawa", "佐川急便"]),
    ("Japan Post", &["japan post", "日本郵便"]),
    (
        "SF Express",
        &[
            "sf express",
            "sf-express",
            "sf international",
            "sf-international",
            "顺丰",
            "順豐",
        ],
    ),
    ("YunExpress", &["yun express", "yunexpress"]),
    ("Cainiao", &["cainiao", "菜鸟"]),
    ("Yanwen", &["yanwen"]),
    ("4PX", &["4px"]),
    ("CNE Express", &["cne express"]),
    (
        "CJ Logistics",
        &["cj대한통운", "cj 대한통운", "cj logistics"],
    ),
    ("DTDC", &["dtdc"]),
    ("Blue Dart", &["blue dart", "bluedart"]),
    ("Delhivery", &["delhivery"]),
    ("India Post", &["india post"]),
    ("Nova Poshta", &["nova poshta", "нова пошта"]),
    ("Russian Post", &["почта россии"]),
    ("CDEK", &["cdek", "сдэк"]),
    ("Packeta", &["packeta", "zásilkovna"]),
    ("Poczta Polska", &["poczta polska"]),
    ("Posti", &["posti"]),
    ("Bring", &["bring"]),
    ("Paack", &["paack"]),
    ("DX", &["dx"]),
    ("APC Overnight", &["apc"]),
    ("Tuffnells", &["tuffnells"]),
    ("Whistl", &["whistl"]),
    (
        "Relay",
        &["relay technologies", "relay.tech", "relay.delivery"],
    ),
    ("ArrowXL", &["arrow xl", "arrowxl"]),
    ("Rhenus", &["rhenus"]),
    ("ePost Global", &["epost global", "epostglobal"]),
    ("Asendia", &["asendia"]),
    ("DSV", &["dsv"]),
    ("Linear Logistics", &["linear logistics"]),
];

const IN_TEXT: &[(&str, &[&str])] = &[
    ("InPost", &["InPost", "In Post", "INPOST"]),
    ("UPS", &["UPS"]),
    ("GLS", &["GLS"]),
    ("An Post", &["An Post", "AN POST"]),
    ("TNT", &["TNT"]),
    ("Bring", &["Bring Parcels", "Posten Bring"]),
    ("DX", &["DX"]),
    ("APC Overnight", &["APC"]),
    ("DSV", &["DSV"]),
];

struct Matcher {
    ac: AhoCorasick,
    owners: Vec<&'static str>,
}

impl Matcher {
    fn build<'a>(
        entries: impl Iterator<Item = (&'static str, &'a [&'a str])>,
        ascii_case_insensitive: bool,
    ) -> Self {
        let mut keys = Vec::new();
        let mut owners = Vec::new();
        for (name, aliases) in entries {
            for alias in aliases {
                keys.push(*alias);
                owners.push(name);
            }
        }
        let ac = AhoCorasick::builder()
            .kind(Some(AhoCorasickKind::ContiguousNFA))
            .ascii_case_insensitive(ascii_case_insensitive)
            .build(keys)
            .expect("invariant: courier aliases can be indexed");
        Self { ac, owners }
    }
}

static SENDERS: LazyLock<Matcher> =
    LazyLock::new(|| Matcher::build(COURIERS.iter().copied(), true));

static NAMES_CI: LazyLock<Matcher> = LazyLock::new(|| {
    Matcher::build(
        COURIERS
            .iter()
            .copied()
            .filter(|(name, _)| !IN_TEXT.iter().any(|(strict, _)| strict == name)),
        true,
    )
});

static NAMES_STRICT: LazyLock<Matcher> =
    LazyLock::new(|| Matcher::build(IN_TEXT.iter().copied(), false));

fn is_edge(c: char) -> bool {
    if c.is_ascii() {
        return !c.is_ascii_alphanumeric();
    }
    !c.is_alphanumeric()
        || is_unspaced(c)
        || matches!(
            c,
            '\u{1100}'..='\u{11FF}'
                | '\u{2E80}'..='\u{2FDF}'
                | '\u{3000}'..='\u{303F}'
                | '\u{3130}'..='\u{318F}'
                | '\u{31F0}'..='\u{31FF}'
                | '\u{A960}'..='\u{A97F}'
                | '\u{D7B0}'..='\u{D7FF}'
                | '\u{F900}'..='\u{FAFF}'
                | '\u{FF65}'..='\u{FFDC}'
                | '\u{1AFF0}'..='\u{1B16F}'
                | '\u{20000}'..='\u{3FFFF}'
        )
}

fn best_match(matcher: &Matcher, text: &str) -> Option<(usize, &'static str)> {
    let mut best: Option<(usize, &'static str)> = None;
    for hit in matcher.ac.find_overlapping_iter(text) {
        let left = text[..hit.start()].chars().next_back();
        if !left.is_none_or(is_edge) {
            continue;
        }
        let right = text[hit.end()..].chars().next();
        if !right.is_none_or(is_edge) {
            continue;
        }
        let start = hit.start() - left.map_or(0, char::len_utf8);
        let name = matcher.owners[hit.pattern().as_usize()];
        if best.is_none_or(|(at, _)| start < at) {
            best = Some((start, name));
        }
    }
    best
}

fn is_upper_or_digit(b: &u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit()
}

/// The courier that sends the email.
pub(crate) fn sending(sender: &str) -> Option<&'static str> {
    if sender.trim().is_empty() {
        return None;
    }
    if sender.is_ascii() {
        return best_match(&SENDERS, sender).map(|(_, name)| name);
    }
    let lower = sender.to_lowercase();
    best_match(&SENDERS, &lower).map(|(_, name)| name)
}

/// The first courier that `text` names.
pub(crate) fn named(text: &str) -> Option<&'static str> {
    if text.trim().is_empty() {
        return None;
    }
    let strict = best_match(&NAMES_STRICT, text);
    if text.is_ascii() {
        let ci = best_match(&NAMES_CI, text);
        return match (ci, strict) {
            (Some((a, name_a)), Some((b, name_b))) => {
                if b < a {
                    Some(name_b)
                } else {
                    Some(name_a)
                }
            }
            (Some((_, name)), None) | (None, Some((_, name))) => Some(name),
            (None, None) => None,
        };
    }
    let lower = text.to_lowercase();
    let ci = best_match(&NAMES_CI, &lower);
    match (ci, strict) {
        (Some((a, name_a)), Some((b, name_b))) => {
            let a_chars = lower[..a].chars().count();
            let b_chars = text[..b].chars().count();
            if b_chars < a_chars {
                Some(name_b)
            } else {
                Some(name_a)
            }
        }
        (Some((_, name)), None) | (None, Some((_, name))) => Some(name),
        (None, None) => None,
    }
}

/// The courier whose tracking numbers look like `number`.
pub(crate) fn from_number(number: &str) -> Option<&'static str> {
    let bare = bare(number);
    let b = bare.as_bytes();
    if b.len() == 13
        && b[0].is_ascii_uppercase()
        && b[1].is_ascii_uppercase()
        && b[2..11].iter().all(u8::is_ascii_digit)
    {
        return match &b[11..13] {
            b"GB" => Some("Royal Mail"),
            b"DE" => Some("Deutsche Post"),
            b"FR" => Some("La Poste"),
            b"NL" => Some("PostNL"),
            b"BE" => Some("Bpost"),
            b"ES" => Some("Correos"),
            b"IT" => Some("Poste Italiane"),
            b"CH" => Some("Swiss Post"),
            b"AU" => Some("Australia Post"),
            b"CA" => Some("Canada Post"),
            b"JP" => Some("Japan Post"),
            _ => None,
        };
    }
    if b.len() == 18 && b.starts_with(b"1Z") && b[2..].iter().all(is_upper_or_digit) {
        return Some("UPS");
    }
    if b.len() == 14 && b.starts_with(b"DT") && b[2..].iter().all(u8::is_ascii_digit) {
        return Some("FedEx");
    }
    if (18..=20).contains(&b.len())
        && b.starts_with(b"JD00")
        && b[4..].iter().all(u8::is_ascii_digit)
    {
        return Some("Yodel");
    }
    if b.len() == 16
        && ((b[0].is_ascii_uppercase()
            && b[1..5].iter().all(u8::is_ascii_digit)
            && b[5].is_ascii_uppercase()
            && b[6..].iter().all(u8::is_ascii_digit))
            || (matches!(b[0], b'H' | b'T')
                && b[1..6].iter().all(is_upper_or_digit)
                && b[6..].iter().all(u8::is_ascii_digit)))
    {
        return Some("Evri");
    }
    if ((12..=15).contains(&b.len())
        && matches!(&b[..3], b"TBA" | b"TBC" | b"TBM")
        && b[3..].iter().all(u8::is_ascii_digit))
        || (b.len() == 12
            && matches!(b[0], b'Q' | b'B' | b'A')
            && b[1].is_ascii_uppercase()
            && b[2..].iter().all(u8::is_ascii_digit))
    {
        return Some("Amazon");
    }
    if b.len() == 18 && b.starts_with(b"YT") && b[2..].iter().all(u8::is_ascii_digit) {
        return Some("YunExpress");
    }
    if b.len() == 22
        && b[0] == b'9'
        && (b'2'..=b'5').contains(&b[1])
        && b[2..].iter().all(u8::is_ascii_digit)
    {
        return Some("USPS");
    }
    if (14..=15).contains(&b.len()) && b.starts_with(b"SF") && b[2..].iter().all(u8::is_ascii_digit)
    {
        return Some("SF Express");
    }
    if (16..=20).contains(&b.len()) && b.starts_with(b"LP") && b[2..].iter().all(u8::is_ascii_digit)
    {
        return Some("Cainiao");
    }
    if (13..=19).contains(&b.len()) && b.starts_with(b"4PX") && b[3..].iter().all(is_upper_or_digit)
    {
        return Some("4PX");
    }
    None
}

/// Whether `number` has the form of a courier's tracking number.
pub(crate) fn is_tracking(number: &str) -> bool {
    if from_number(number).is_some() {
        return true;
    }
    let bare = bare(number);
    let b = bare.as_bytes();
    (19..=21).contains(&b.len()) && b.starts_with(b"JJD00") && b[5..].iter().all(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_names_a_courier_only_by_its_own_name() {
        for (text, wanted) in [
            ("We will bring your lamp and put a card in post", None),
            ("Visit our pop-ups this week", None),
            ("Sent with UPS today", Some("UPS")),
            ("Collect it from an InPost locker", Some("InPost")),
            ("dhl will deliver it", Some("DHL")),
            ("荷物は佐川急便でお届けします", Some("Sagawa")),
            ("包裹已由顺丰速运揽收", Some("SF Express")),
            ("CJ대한통운으로 발송", Some("CJ Logistics")),
            ("DHLでお届け", Some("DHL")),
            ("จัดส่งโดยDHLวันนี้", Some("DHL")),
            ("ヤマト運輸でお届けします", Some("Yamato")),
            ("Почта России доставит посылку", Some("Russian Post")),
            ("Zásilkovna doručí balík", Some("Packeta")),
            ("Sent via DX Express then DHL", Some("DX")),
            ("Sent via DHL then UPS", Some("DHL")),
            ("Sent via UPS then DHL", Some("UPS")),
            ("bring parcels today", None),
            ("Bring Parcels today", Some("Bring")),
            ("UPSdelivery", None),
            ("myUPS", None),
            ("dx deliveryx", None),
            ("DX deliveryx", Some("DX")),
        ] {
            assert_eq!(named(text), wanted, "{text}");
        }
        assert_eq!(sending("Bring bring.example"), Some("Bring"));
        assert_eq!(sending("DX Express dx.example"), Some("DX"));
        assert_eq!(sending("Tracking ups.example"), Some("UPS"));
        assert_eq!(from_number("JJD0002233445566778"), None);
        assert!(is_tracking("JJD0002233445566778"));
        assert_eq!(from_number("RR123456789DE"), Some("Deutsche Post"));
        assert_eq!(from_number("CB123456789FR"), Some("La Poste"));
        assert_eq!(from_number("1Z5R89390357567127"), Some("UPS"));
        assert_eq!(from_number("TBA1234567890"), Some("Amazon"));
        assert_eq!(from_number("H00A1B1234567890"), Some("Evri"));
        assert_eq!(from_number("4PX1234567890AB"), Some("4PX"));
    }
}
