use crate::bare;
use aho_corasick::AhoCorasick;
use regex::Regex;
use std::sync::LazyLock;

const COURIERS: &[(&str, &str, &[&str])] = &[
    ("Royal Mail", r"royal ?mail", &["royal"]),
    ("Parcelforce", r"parcel ?force", &["parcel"]),
    ("Evri", r"evri|hermes", &["evri", "hermes"]),
    ("DPD", r"dpd", &["dpd"]),
    ("Yodel", r"yodel", &["yodel"]),
    ("InPost", r"in ?post", &["inpost", "in post"]),
    ("UPS", r"ups", &["ups"]),
    ("FedEx", r"fed ?ex", &["fedex", "fed ex"]),
    ("DHL", r"dhl", &["dhl"]),
    ("USPS", r"usps|us postal service", &["usps", "us postal"]),
    ("Amazon", r"amazon (?:logistics|shipping)", &["amazon "]),
    ("GLS", r"gls", &["gls"]),
    ("PostNord", r"post ?nord", &["postnord", "post nord"]),
    ("PostNL", r"post ?nl", &["postnl", "post nl"]),
    ("Bpost", r"bpost", &["bpost"]),
    ("Deutsche Post", r"deutsche post", &["deutsche post"]),
    (
        "La Poste",
        r"la poste|colissimo",
        &["la poste", "colissimo"],
    ),
    ("Chronopost", r"chronopost", &["chronopost"]),
    ("Mondial Relay", r"mondial relay", &["mondial relay"]),
    ("Correos", r"correos", &["correos"]),
    ("Correios", r"correios", &["correios"]),
    ("CTT", r"ctt", &["ctt"]),
    ("Poste Italiane", r"poste italiane", &["poste italiane"]),
    ("BRT", r"brt|bartolini", &["brt", "bartolini"]),
    (
        "Swiss Post",
        r"swiss post|die post",
        &["swiss post", "die post"],
    ),
    ("An Post", r"an post", &["an post"]),
    (
        "Australia Post",
        r"australia post|auspost",
        &["australia post", "auspost"],
    ),
    ("NZ Post", r"nz post", &["nz post"]),
    (
        "Canada Post",
        r"canada post|postes canada",
        &["canada post", "postes canada"],
    ),
    ("Purolator", r"purolator", &["purolator"]),
    ("OnTrac", r"ontrac", &["ontrac"]),
    ("LaserShip", r"lasership", &["lasership"]),
    ("TNT", r"tnt", &["tnt"]),
    ("Aramex", r"aramex", &["aramex"]),
    ("The Courier Guy", r"the courier guy", &["the courier guy"]),
    ("Dawn Wing", r"dawn ?wing", &["dawnwing", "dawn wing"]),
    ("PEP Paxi", r"paxi", &["paxi"]),
    (
        "SAPO",
        r"sapo|south african post office",
        &["sapo", "south african post"],
    ),
    ("Yamato", r"yamato|ヤマト(?:運輸)?", &["yamato", "ヤマト"]),
    ("Sagawa", r"sagawa|佐川急便", &["sagawa", "佐川急便"]),
    (
        "Japan Post",
        r"japan post|日本郵便",
        &["japan post", "日本郵便"],
    ),
    (
        "SF Express",
        r"sf[ -](?:express|international)|顺丰|順豐",
        &["sf ", "sf-", "顺丰", "順豐"],
    ),
    (
        "YunExpress",
        r"yun ?express",
        &["yunexpress", "yun express"],
    ),
    ("Cainiao", r"cainiao|菜鸟", &["cainiao", "菜鸟"]),
    ("Yanwen", r"yanwen", &["yanwen"]),
    ("4PX", r"4px", &["4px"]),
    ("CNE Express", r"cne express", &["cne express"]),
    (
        "CJ Logistics",
        r"cj ?대한통운|cj logistics",
        &["cj", "대한통운"],
    ),
    ("DTDC", r"dtdc", &["dtdc"]),
    ("Blue Dart", r"blue ?dart", &["bluedart", "blue dart"]),
    ("Delhivery", r"delhivery", &["delhivery"]),
    ("India Post", r"india post", &["india post"]),
    (
        "Nova Poshta",
        r"nova poshta|нова пошта",
        &["nova poshta", "нова пошта"],
    ),
    ("Russian Post", r"почта россии", &["почта россии"]),
    ("CDEK", r"cdek|сдэк", &["cdek", "сдэк"]),
    ("Packeta", r"packeta|zásilkovna", &["packeta", "zásilkovna"]),
    ("Poczta Polska", r"poczta polska", &["poczta polska"]),
    ("Posti", r"posti", &["posti"]),
    ("Bring", r"bring(?: parcels)?", &["bring"]),
    ("Paack", r"paack", &["paack"]),
    ("DX", r"dx(?: express| delivery| freight)?", &["dx"]),
    ("APC Overnight", r"apc(?: overnight)?", &["apc"]),
    ("Tuffnells", r"tuffnells", &["tuffnells"]),
    ("Whistl", r"whistl", &["whistl"]),
    (
        "Relay",
        r"relay technologies|relay\.(?:tech|delivery)",
        &["relay"],
    ),
    ("ArrowXL", r"arrow ?xl", &["arrowxl", "arrow xl"]),
    ("Rhenus", r"rhenus", &["rhenus"]),
    ("ePost Global", r"epost ?global", &["epost"]),
    ("Asendia", r"asendia", &["asendia"]),
    ("DSV", r"dsv", &["dsv"]),
    (
        "Linear Logistics",
        r"linear logistics",
        &["linear logistics"],
    ),
];

const IN_TEXT: &[(&str, &str)] = &[
    ("InPost", r"In ?Post|INPOST"),
    ("UPS", r"UPS"),
    ("GLS", r"GLS"),
    ("An Post", r"An Post|AN POST"),
    ("TNT", r"TNT"),
    ("Bring", r"Bring Parcels|Posten Bring"),
    ("DX", r"DX(?: Express| Delivery| Freight)?"),
    ("APC Overnight", r"APC(?: Overnight)?"),
    ("DSV", r"DSV"),
];

const FORMATS: &[(&str, &str)] = &[
    ("Royal Mail", r"^[A-Z]{2}[0-9]{9}GB$"),
    ("Deutsche Post", r"^[A-Z]{2}[0-9]{9}DE$"),
    ("La Poste", r"^[A-Z]{2}[0-9]{9}FR$"),
    ("PostNL", r"^[A-Z]{2}[0-9]{9}NL$"),
    ("Bpost", r"^[A-Z]{2}[0-9]{9}BE$"),
    ("Correos", r"^[A-Z]{2}[0-9]{9}ES$"),
    ("Poste Italiane", r"^[A-Z]{2}[0-9]{9}IT$"),
    ("Swiss Post", r"^[A-Z]{2}[0-9]{9}CH$"),
    ("Australia Post", r"^[A-Z]{2}[0-9]{9}AU$"),
    ("Canada Post", r"^[A-Z]{2}[0-9]{9}CA$"),
    ("Japan Post", r"^[A-Z]{2}[0-9]{9}JP$"),
    ("UPS", r"^1Z[0-9A-Z]{16}$"),
    ("FedEx", r"^DT[0-9]{12}$"),
    ("Yodel", r"^JD00[0-9]{14,16}$"),
    (
        "Evri",
        r"^(?:[A-Z][0-9]{4}[A-Z][0-9]{10}|[HT][0-9A-Z]{5}[0-9]{10})$",
    ),
    (
        "Amazon",
        r"^(?:TBA|TBC|TBM)[0-9]{9,12}$|^[QBA][A-Z][0-9]{10}$",
    ),
    ("YunExpress", r"^YT[0-9]{16}$"),
    ("USPS", r"^9[2-5][0-9]{20}$"),
    ("SF Express", r"^SF[0-9]{12,13}$"),
    ("Cainiao", r"^LP[0-9]{14,18}$"),
    ("4PX", r"^4PX[0-9A-Z]{10,16}$"),
];

const EDGE: &str = r"[^\p{L}\p{N}]|[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}\p{Thai}]";

fn whole(case: &str, pattern: &str) -> Regex {
    Regex::new(&format!("{case}(?:^|{EDGE})(?:{pattern})(?:$|{EDGE})"))
        .expect("invariant: the courier patterns are valid")
}

struct Prefilter {
    ac: AhoCorasick,
    owners: Vec<usize>,
}

static PREFILTER: LazyLock<Prefilter> = LazyLock::new(|| {
    let mut keys = Vec::new();
    let mut owners = Vec::new();
    for (index, (_, _, hints)) in COURIERS.iter().enumerate() {
        for hint in *hints {
            keys.push(*hint);
            owners.push(index);
        }
    }
    let ac = AhoCorasick::builder()
        .ascii_case_insensitive(true)
        .build(keys)
        .expect("invariant: courier hints can be indexed");
    Prefilter { ac, owners }
});

static SENDERS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    COURIERS
        .iter()
        .map(|(name, pattern, _)| (*name, whole("(?i)", pattern)))
        .collect()
});

static NAMES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    COURIERS
        .iter()
        .map(|(name, pattern, _)| {
            let strict = IN_TEXT.iter().find(|(strict, _)| strict == name);
            let found =
                strict.map_or_else(|| whole("(?i)", pattern), |(_, pattern)| whole("", pattern));
            (*name, found)
        })
        .collect()
});

static SHAPES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    FORMATS
        .iter()
        .map(|(name, pattern)| {
            let found = Regex::new(pattern).expect("invariant: the number patterns are valid");
            (*name, found)
        })
        .collect()
});

static SHARED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^JJD00[0-9]{14,16}$").expect("invariant: the shared pattern is valid")
});

fn first(names: &[(&'static str, Regex)], text: &str) -> Option<&'static str> {
    if text.trim().is_empty() {
        return None;
    }
    let mut checked = [0u64; 2];
    let mut best: Option<(usize, &'static str)> = None;
    for hit in PREFILTER.ac.find_iter(text) {
        let index = PREFILTER.owners[hit.pattern().as_usize()];
        let word = index >> 6;
        let bit = 1u64 << (index & 63);
        if (checked[word] & bit) != 0 {
            continue;
        }
        checked[word] |= bit;
        let (name, pattern) = &names[index];
        if let Some(found) = pattern.find(text) {
            if best.is_none_or(|(at, _)| found.start() < at) {
                best = Some((found.start(), *name));
            }
        }
    }
    best.map(|(_, name)| name)
}

/// The courier that sends the email.
pub(crate) fn sending(sender: &str) -> Option<&'static str> {
    first(&SENDERS, sender)
}

/// The first courier that `text` names.
pub(crate) fn named(text: &str) -> Option<&'static str> {
    first(&NAMES, text)
}

/// The courier whose tracking numbers look like `number`.
pub(crate) fn from_number(number: &str) -> Option<&'static str> {
    let bare = bare(number);
    SHAPES
        .iter()
        .find(|(_, pattern)| pattern.is_match(&bare))
        .map(|(name, _)| *name)
}

/// Whether `number` has the form of a courier's tracking number.
pub(crate) fn is_tracking(number: &str) -> bool {
    from_number(number).is_some() || SHARED.is_match(&bare(number))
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
        ] {
            assert_eq!(named(text), wanted, "{text}");
        }
        assert_eq!(sending("Bring bring.example"), Some("Bring"));
        assert_eq!(from_number("JJD0002233445566778"), None);
        assert!(is_tracking("JJD0002233445566778"));
        assert_eq!(sending("Tracking ups.example"), Some("UPS"));
        assert_eq!(from_number("RR123456789DE"), Some("Deutsche Post"));
        assert_eq!(from_number("CB123456789FR"), Some("La Poste"));
    }
}
