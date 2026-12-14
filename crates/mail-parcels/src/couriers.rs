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

const FORMATS: &[(&str, &str)] = &[
    ("Royal Mail", r"^[A-Z]{2}[0-9]{9}GB$"),
    ("UPS", r"^1Z[0-9A-Z]{16}$"),
    ("Yodel", r"^(?:JD|JJD)00[0-9]{14,16}$"),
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

static NAMES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    COURIERS
        .iter()
        .map(|(name, pattern)| {
            let whole = format!(r"(?i)(?:^|[^\p{{L}}\p{{N}}])(?:{pattern})(?:$|[^\p{{L}}\p{{N}}])");
            let found = Regex::new(&whole).expect("invariant: the courier patterns are valid");
            (*name, found)
        })
        .collect()
});

static SHAPES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    FORMATS
        .iter()
        .map(|(name, pattern)| {
            let found = Regex::new(pattern).expect("invariant: the number patterns are valid");
            (*name, found)
        })
        .collect()
});

/// The first courier that `text` names, and where.
pub(crate) fn named(text: &str) -> Option<(usize, &'static str)> {
    NAMES
        .iter()
        .filter_map(|(name, pattern)| Some((pattern.find(text)?.start(), *name)))
        .min_by_key(|(at, _)| *at)
}

/// The courier whose tracking numbers look like `number`.
pub(crate) fn from_number(number: &str) -> Option<&'static str> {
    let bare: String = number
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    SHAPES
        .iter()
        .find(|(_, pattern)| pattern.is_match(&bare))
        .map(|(name, _)| *name)
}
