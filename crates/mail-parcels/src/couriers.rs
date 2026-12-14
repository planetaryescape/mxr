use crate::bare;
use regex::Regex;
use std::sync::LazyLock;

const COURIERS: &[(&str, &str)] = &[
    ("Royal Mail", r"royal ?mail"),
    ("Parcelforce", r"parcel ?force"),
    ("Evri", r"evri|hermes"),
    ("DPD", r"dpd"),
    ("Yodel", r"yodel"),
    ("InPost", r"in ?post"),
    ("UPS", r"ups"),
    ("FedEx", r"fed ?ex"),
    ("DHL", r"dhl"),
    ("USPS", r"usps|us postal service"),
    ("Amazon", r"amazon (?:logistics|shipping)"),
    ("GLS", r"gls"),
    ("PostNord", r"post ?nord"),
    ("PostNL", r"post ?nl"),
    ("Bpost", r"bpost"),
    ("Deutsche Post", r"deutsche post"),
    ("La Poste", r"la poste|colissimo"),
    ("Chronopost", r"chronopost"),
    ("Mondial Relay", r"mondial relay"),
    ("Correos", r"correos"),
    ("Correios", r"correios"),
    ("CTT", r"ctt"),
    ("Poste Italiane", r"poste italiane"),
    ("BRT", r"brt|bartolini"),
    ("Swiss Post", r"swiss post|die post"),
    ("An Post", r"an post"),
    ("Australia Post", r"australia post|auspost"),
    ("NZ Post", r"nz post"),
    ("Canada Post", r"canada post|postes canada"),
    ("Purolator", r"purolator"),
    ("OnTrac", r"ontrac"),
    ("LaserShip", r"lasership"),
    ("TNT", r"tnt"),
    ("Aramex", r"aramex"),
    ("The Courier Guy", r"the courier guy"),
    ("Dawn Wing", r"dawn ?wing"),
    ("PEP Paxi", r"paxi"),
    ("SAPO", r"sapo|south african post office"),
    ("Yamato", r"yamato|ヤマト(?:運輸)?"),
    ("Sagawa", r"sagawa|佐川急便"),
    ("Japan Post", r"japan post|日本郵便"),
    ("SF Express", r"sf[ -](?:express|international)|顺丰|順豐"),
    ("YunExpress", r"yun ?express"),
    ("Cainiao", r"cainiao|菜鸟"),
    ("Yanwen", r"yanwen"),
    ("4PX", r"4px"),
    ("CNE Express", r"cne express"),
    ("CJ Logistics", r"cj ?대한통운|cj logistics"),
    ("DTDC", r"dtdc"),
    ("Blue Dart", r"blue ?dart"),
    ("Delhivery", r"delhivery"),
    ("India Post", r"india post"),
    ("Nova Poshta", r"nova poshta|нова пошта"),
    ("Russian Post", r"почта россии"),
    ("CDEK", r"cdek|сдэк"),
    ("Packeta", r"packeta|zásilkovna"),
    ("Poczta Polska", r"poczta polska"),
    ("Posti", r"posti"),
    ("Bring", r"bring(?: parcels)?"),
    ("Paack", r"paack"),
    ("DX", r"dx(?: express| delivery| freight)?"),
    ("APC Overnight", r"apc(?: overnight)?"),
    ("Tuffnells", r"tuffnells"),
    ("Whistl", r"whistl"),
    ("Relay", r"relay technologies|relay\.(?:tech|delivery)"),
    ("ArrowXL", r"arrow ?xl"),
    ("Rhenus", r"rhenus"),
    ("ePost Global", r"epost ?global"),
    ("Asendia", r"asendia"),
    ("DSV", r"dsv"),
    ("Linear Logistics", r"linear logistics"),
];

/// How a text names the couriers whose names are also common words or short
/// codes. The case of the letters counts here.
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
    ("UPS", r"^1Z[0-9A-Z]{16}$"),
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
];

static SENDERS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    COURIERS
        .iter()
        .map(|(name, pattern)| (*name, whole("(?i)", pattern)))
        .collect()
});

static NAMES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    COURIERS
        .iter()
        .map(|(name, pattern)| {
            let strict = IN_TEXT.iter().find(|(strict, _)| strict == name);
            let found =
                strict.map_or_else(|| whole("(?i)", pattern), |(_, pattern)| whole("", pattern));
            (*name, found)
        })
        .collect()
});

/// What can stand next to a name: no letter or digit, except in the scripts
/// that put no space between words.
const EDGE: &str = r"[^\p{L}\p{N}]|[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}\p{Thai}]";

fn whole(case: &str, pattern: &str) -> Regex {
    Regex::new(&format!("{case}(?:^|{EDGE})(?:{pattern})(?:$|{EDGE})"))
        .expect("invariant: the courier patterns are valid")
}

static SHAPES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    FORMATS
        .iter()
        .map(|(name, pattern)| {
            let found = Regex::new(pattern).expect("invariant: the number patterns are valid");
            (*name, found)
        })
        .collect()
});

/// The form of number that DHL and Yodel share.
static SHARED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^JJD00[0-9]{14,16}$").expect("invariant: the shared pattern is valid")
});

/// The courier that sends the email.
pub(crate) fn sending(sender: &str) -> Option<&'static str> {
    first(&SENDERS, sender)
}

/// The first courier that `text` names.
pub(crate) fn named(text: &str) -> Option<&'static str> {
    first(&NAMES, text)
}

fn first(names: &[(&'static str, Regex)], text: &str) -> Option<&'static str> {
    names
        .iter()
        .filter_map(|(name, pattern)| Some((pattern.find(text)?.start(), *name)))
        .min_by_key(|(at, _)| *at)
        .map(|(_, name)| name)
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
    }
}
