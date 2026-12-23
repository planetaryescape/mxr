use crate::DeliveryStatus;

pub const CARRIER_DOMAINS: &[&str] = &[
    "ups.com",
    "fedex.com",
    "usps.com",
    "email.usps.com",
    "informeddelivery.usps.com",
    "dhl.com",
    "dhl.de",
    "dpdhl.com",
    "royalmail.com",
    "royalmail.net",
    "parcelforce.com",
    "canadapost.ca",
    "canadapost-postescanada.ca",
    "auspost.com.au",
    "nzpost.co.nz",
    "dpd.com",
    "dpd.co.uk",
    "dpdlocal.co.uk",
    "gls-group.eu",
    "gls-group.com",
    "evri.com",
    "hermes-europe.co.uk",
    "myhermes.co.uk",
    "yodel.co.uk",
    "inpost.co.uk",
    "inpost.pl",
    "ontrac.com",
    "lasership.com",
    "purolator.com",
    "postnord.com",
    "postnl.nl",
    "bpost.be",
    "chronopost.fr",
    "colissimo.fr",
    "laposte.fr",
    "mondialrelay.fr",
    "correos.es",
    "poste.it",
    "brt.it",
    "post.ch",
    "anpost.com",
    "aramex.com",
    "sf-express.com",
    "cainiao.com",
    "yunexpress.com",
    "4px.com",
    "packeta.com",
    "kuronekoyamato.co.jp",
    "sagawa-exp.co.jp",
    "dxdelivery.com",
    "apc-overnight.com",
    "whistl.co.uk",
    "arrowxl.co.uk",
    "relay.delivery",
    "relay.tech",
    "relaytech.co",
    "asendia.com",
    "shipment-tracking.amazon.com",
    "shipment-tracking.amazon.co.uk",
];

pub const ECOMMERCE_DOMAINS: &[&str] = &[
    "amazon.com",
    "amazon.co.uk",
    "amazon.de",
    "amazon.ca",
    "amazon.fr",
    "ebay.com",
    "ebay.co.uk",
    "etsy.com",
    "walmart.com",
    "target.com",
    "bestbuy.com",
    "aliexpress.com",
    "shein.com",
    "temu.com",
    "asos.com",
    "apple.com",
    "zalando.com",
    "shop.app",
    "shopifyemail.com",
];

pub const MEAL_DOMAINS: &[&str] = &[
    "deliveroo.co.uk",
    "deliveroo.com",
    "ubereats.com",
    "just-eat.co.uk",
    "justeat.com",
    "ocado.com",
    "hellofresh.co.uk",
    "hellofresh.com",
    "gousto.co.uk",
    "doordash.com",
    "grubhub.com",
    "instacart.com",
    "wolt.com",
    "glovoapp.com",
];

pub const MEAL_BRANDS: &[&str] = &[
    "uber eats",
    "ubereats",
    "deliveroo",
    "just eat",
    "just-eat",
    "doordash",
    "grubhub",
    "instacart",
    "hellofresh",
    "gousto",
];

pub fn is_meal_domain(domain: &str) -> bool {
    let d = domain.trim_start_matches("www.").to_ascii_lowercase();
    MEAL_DOMAINS
        .iter()
        .any(|m| d == *m || d.ends_with(&format!(".{m}")))
}

pub const DIGITAL_STOREFRONT_HINTS: &[&str] = &[
    "googleplay-noreply",
    "play.google.com",
    "steampowered.com",
    "epicgames.com",
    "playstation.com",
    "xbox.com",
    "nintendo.com",
];

pub fn is_digital_storefront(from_name: &str, from_domain: &str, subject: &str) -> bool {
    let name_l = from_name.to_ascii_lowercase();
    let domain_l = from_domain.to_ascii_lowercase();
    let subj_l = subject.to_ascii_lowercase();
    if name_l.contains("google play") || subj_l.contains("google play") {
        return true;
    }
    DIGITAL_STOREFRONT_HINTS
        .iter()
        .any(|hint| domain_l.contains(hint) || name_l.contains(hint))
}

pub fn is_meal_sender(from_name: &str, from_domain: &str, subject: &str) -> bool {
    if is_meal_domain(from_domain) {
        return true;
    }
    let name_l = from_name.to_ascii_lowercase();
    let subj_l = subject.to_ascii_lowercase();
    MEAL_BRANDS
        .iter()
        .any(|brand| name_l.contains(brand) || subj_l.contains(brand))
}

pub fn carrier_from_domain(domain: &str) -> Option<&'static str> {
    let d = domain.trim_start_matches("www.").to_ascii_lowercase();
    let table: &[(&str, &str)] = &[
        ("ups.com", "ups"),
        ("fedex.com", "fedex"),
        ("usps.com", "usps"),
        ("dhl", "dhl"),
        ("royalmail", "royal_mail"),
        ("parcelforce", "parcelforce"),
        ("canadapost", "canada_post"),
        ("auspost", "auspost"),
        ("nzpost", "nz_post"),
        ("dpdlocal", "dpd"),
        ("dpd.", "dpd"),
        ("gls-group", "gls"),
        ("evri.com", "evri"),
        ("hermes", "evri"),
        ("yodel", "yodel"),
        ("inpost", "inpost"),
        ("ontrac.com", "ontrac"),
        ("lasership.com", "lasership"),
        ("purolator.com", "purolator"),
        ("postnord", "postnord"),
        ("postnl", "postnl"),
        ("bpost", "bpost"),
        ("chronopost", "chronopost"),
        ("colissimo", "colissimo"),
        ("laposte", "la_poste"),
        ("mondialrelay", "mondial_relay"),
        ("correos", "correos"),
        ("poste.it", "poste_italiane"),
        ("brt.it", "brt"),
        ("post.ch", "swiss_post"),
        ("anpost", "an_post"),
        ("aramex.com", "aramex"),
        ("sf-express.com", "sf_express"),
        ("cainiao.com", "cainiao"),
        ("yunexpress", "yunexpress"),
        ("4px.com", "4px"),
        ("packeta", "packeta"),
        ("kuronekoyamato", "yamato"),
        ("sagawa", "sagawa"),
        ("dxdelivery", "dx"),
        ("apc-overnight", "apc_overnight"),
        ("whistl", "whistl"),
        ("arrowxl", "arrowxl"),
        ("relay.delivery", "relay"),
        ("relay.tech", "relay"),
        ("relaytech", "relay"),
        ("asendia", "asendia"),
        ("amazon", "amazon"),
    ];
    table
        .iter()
        .find(|(needle, _)| d.contains(needle))
        .map(|(_, code)| *code)
}

pub fn normalize_carrier(courier: &str) -> String {
    let l = courier.trim().to_lowercase();
    let code = if l.contains("ups") {
        "ups"
    } else if l.contains("fedex") || l.contains("fed ex") {
        "fedex"
    } else if l.contains("usps") || l.contains("united states postal") || l.contains("us postal") {
        "usps"
    } else if l.contains("dhl") {
        "dhl"
    } else if l.contains("royal mail") || l.contains("royalmail") {
        "royal_mail"
    } else if l.contains("parcelforce") || l.contains("parcel force") {
        "parcelforce"
    } else if l.contains("evri") || l.contains("hermes") {
        "evri"
    } else if l.contains("dpd") {
        "dpd"
    } else if l.contains("yodel") {
        "yodel"
    } else if l.contains("inpost") || l.contains("in post") {
        "inpost"
    } else if l.contains("canada post") || l.contains("postes canada") {
        "canada_post"
    } else if l.contains("australia") || l.contains("auspost") {
        "auspost"
    } else if l.contains("nz post") {
        "nz_post"
    } else if l.contains("gls") {
        "gls"
    } else if l.contains("postnl") || l.contains("post nl") {
        "postnl"
    } else if l.contains("postnord") || l.contains("post nord") {
        "postnord"
    } else if l.contains("bpost") {
        "bpost"
    } else if l.contains("deutsche post") {
        "deutsche_post"
    } else if l.contains("la poste") {
        "la_poste"
    } else if l.contains("colissimo") {
        "colissimo"
    } else if l.contains("chronopost") {
        "chronopost"
    } else if l.contains("ontrac") {
        "ontrac"
    } else if l.contains("lasership") {
        "lasership"
    } else if l.contains("amazon") {
        "amazon"
    } else if l.contains("yamato") {
        "yamato"
    } else if l.contains("sagawa") {
        "sagawa"
    } else if l.contains("sf express") || l.contains("sf-express") {
        "sf_express"
    } else if l.contains("yunexpress") || l.contains("yun express") {
        "yunexpress"
    } else if l.contains("cainiao") {
        "cainiao"
    } else if l.contains("4px") {
        "4px"
    } else if l == "relay" || l.contains("relay tech") || l.contains("relay.delivery") {
        "relay"
    } else {
        return l.split_whitespace().collect::<Vec<_>>().join("_");
    };
    code.to_string()
}

pub const STAGE_KEYWORDS: &[(DeliveryStatus, &[&str])] = &[
    (
        DeliveryStatus::Delivered,
        &[
            "was delivered",
            "has been delivered",
            "delivery complete",
            "your package has arrived",
            "package was delivered",
            "successfully delivered",
            "delivered to",
        ],
    ),
    (
        DeliveryStatus::OutForDelivery,
        &[
            "out for delivery",
            "arriving today",
            "arriving soon",
            "on board for delivery",
            "will be delivered today",
            "your driver is",
        ],
    ),
    (
        DeliveryStatus::Exception,
        &[
            "delivery delayed",
            "delivery attempt",
            "we missed you",
            "held at",
            "available for pickup",
            "could not be delivered",
            "couldn't deliver",
            "delivery exception",
            "action required",
            "delivery failed",
        ],
    ),
    (
        DeliveryStatus::InTransit,
        &[
            "in transit",
            "on its way",
            "on the way",
            "has shipped",
            "have shipped",
            "shipment confirmation",
            "your order has shipped",
            "dispatched",
            "tracking number",
            "track your package",
            "track your order",
            "track your shipment",
        ],
    ),
    (
        DeliveryStatus::InfoReceived,
        &[
            "label created",
            "ready to ship",
            "preparing your order",
            "shipping soon",
            "order is being prepared",
            "expecting your",
        ],
    ),
    (
        DeliveryStatus::Ordered,
        &[
            "order confirmation",
            "order confirmed",
            "order is confirmed",
            "thanks for your order",
            "thank you for your order",
            "we received your order",
            "order placed",
            "your order #",
            "confirmation of your order",
            "order received",
        ],
    ),
];

pub const PROMO_KEYWORDS: &[&str] = &[
    "% off",
    " sale",
    "deal",
    "save up to",
    "coupon",
    "promo code",
    "shop now",
    "limited time",
    "new arrivals",
    "back in stock",
    "your cart",
    "cart is waiting",
    "flash sale",
    "clearance",
    "free shipping",
    "best sellers",
    "gift guide",
];

pub const SUBSCRIPTION_KEYWORDS: &[&str] = &[
    "subscription",
    "renewed",
    "auto-renew",
    "your plan",
    "membership",
    "invoice",
    "payment received",
    "receipt for your payment",
    "billing",
];

pub const REVIEW_KEYWORDS: &[&str] = &[
    "how was your delivery",
    "how did your courier do",
    "how your delivery went",
    "rate your delivery",
    "rate your courier",
    "rate your",
    "leave a review",
    "review your purchase",
    "how did we do",
    "write a review",
    "rate your purchase",
    "tell us about your",
];
