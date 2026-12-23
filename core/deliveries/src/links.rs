use crate::data::carrier_from_domain;
use crate::tracking::{self, ValidatedTracking};
use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkExtract {
    pub tracking: Vec<ValidatedTracking>,
    pub tracking_url: Option<String>,
    pub carrier: Option<String>,
    pub shipment_id: Option<String>,
}

static ANCHOR_HREF: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r#"(?is)<a\b[^>]*\bhref\s*=\s*["'](https?://[^"'\s<>]{8,1024})["'][^>]*>(.*?)</a>"#,
    )
});

static TAG_STRIP: Lazy<Regex> = Lazy::new(|| crate::bounded_regex(r"<[^>]+>"));

static TRACKING_PARAM: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?:^|[?&])(?:tracknum|trknbr|tracking|trackingnumber|tracking_number|trackingno|parcel|parcelnumber|parcel_number|consignment|waybill|awb|barcode|shipment_number|pieceid|numbers)=([A-Za-z0-9\-]{8,35})",
    )
});

static SHIPMENT_ID_PARAM: Lazy<Regex> = Lazy::new(|| {
    crate::bounded_regex(
        r"(?i)(?:(?:^|[?&])(?:shipmentid|shipment_id|packageid|package_id|packageindex|pkgid|deliveryid)=([A-Za-z0-9_\-]{3,40})|/shipments?/([A-Za-z0-9_\-]{4,40})(?:[/?#]|$))",
    )
});

const TRACKING_AGGREGATORS: &[&str] = &[
    "aftership.com",
    "narvar.com",
    "17track.net",
    "parcelsapp.com",
    "shop.app",
    "track.amazon",
    "trackingmore.com",
    "ship24.com",
    "ordertracker.com",
    "parcelmonitor.com",
    "metapack.com",
    "sorted.com",
];

const IGNORE_HOSTS: &[&str] = &[
    "facebook.com",
    "instagram.com",
    "twitter.com",
    "x.com",
    "youtube.com",
    "linkedin.com",
    "play.google.com",
    "apps.apple.com",
];

const IGNORE_URL_HINTS: &[&str] = &[
    "unsubscribe",
    "privacy",
    "terms",
    "help",
    "support",
    "apple.com/app",
    "ourapp",
    "yourdpd",
    "download",
    "feedback",
    "survey",
    "review",
];

const TRACK_ANCHOR_HINTS: &[&str] = &[
    "track",
    "parcel",
    "shipment",
    "delivery",
    "verfolg",
    "suivi",
    "seguimiento",
    "rastre",
    "traccia",
    "volg",
    "śledź",
];

pub fn extract(html: Option<&str>) -> LinkExtract {
    let Some(html) = html else {
        return LinkExtract::default();
    };
    let mut out = LinkExtract::default();
    let mut seen_numbers = std::collections::HashSet::new();

    for cap in ANCHOR_HREF.captures_iter(html).take(120) {
        let Some(raw_href) = cap.get(1).map(|m| m.as_str()) else {
            continue;
        };
        let url = decode_entities(raw_href);
        let lower_url = url.to_ascii_lowercase();
        let host = host_of(&lower_url);
        let ignored_host = host.is_some_and(|h| {
            IGNORE_HOSTS
                .iter()
                .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        });
        if ignored_host || IGNORE_URL_HINTS.iter().any(|h| lower_url.contains(h)) {
            continue;
        }
        let host_carrier = host.and_then(carrier_from_domain);
        let is_aggregator = host.is_some_and(|h| {
            TRACKING_AGGREGATORS
                .iter()
                .any(|agg| h == *agg || h.ends_with(&format!(".{agg}")))
        });
        let anchor_raw = cap.get(2).map_or("", |m| m.as_str());
        let anchor_text = TAG_STRIP.replace_all(anchor_raw, " ").to_ascii_lowercase();
        let anchor_tracks = TRACK_ANCHOR_HINTS.iter().any(|h| anchor_text.contains(h));
        let url_tracks = lower_url.contains("track")
            || lower_url.contains("parcel")
            || lower_url.contains("shipment")
            || lower_url.contains("/d/");

        if out.carrier.is_none() {
            if let Some(c) = host_carrier {
                out.carrier = Some(c.to_string());
            }
        }
        if out.shipment_id.is_none() {
            if let Some(id) = extract_shipment_id(&url) {
                out.shipment_id = Some(id);
            }
        }

        let mut matched_number = false;
        for m in TRACKING_PARAM.captures_iter(&url) {
            if let Some(raw_num) = m.get(1).map(|v| v.as_str()) {
                if let Some(mut vt) = tracking::validate_single(raw_num, host_carrier) {
                    if vt.tracking_url.is_none() {
                        vt.tracking_url = Some(url.clone());
                    }
                    if seen_numbers.insert(vt.number.clone()) {
                        out.tracking.push(vt);
                    }
                    matched_number = true;
                }
            }
        }

        if host_carrier.is_some() || is_aggregator {
            for mut vt in tracking::extract_with_carrier(&url, host_carrier) {
                if vt.tracking_url.is_none() {
                    vt.tracking_url = Some(url.clone());
                }
                if seen_numbers.insert(vt.number.clone()) {
                    out.tracking.push(vt);
                }
                matched_number = true;
            }
        }

        if out.tracking_url.is_none()
            && (matched_number
                || ((host_carrier.is_some() || is_aggregator) && (url_tracks || anchor_tracks))
                || (anchor_tracks && url_tracks))
        {
            out.tracking_url = Some(url);
        }
    }

    out
}

fn extract_shipment_id(url: &str) -> Option<String> {
    let cap = SHIPMENT_ID_PARAM.captures(url)?;
    let raw = cap.get(1).or_else(|| cap.get(2))?.as_str().trim();
    if raw.len() >= 3 && raw.chars().any(|c| c.is_ascii_digit()) {
        Some(raw.to_string())
    } else {
        None
    }
}

fn host_of(lower_url: &str) -> Option<&str> {
    let rest = lower_url
        .strip_prefix("https://")
        .or_else(|| lower_url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#', ':']).next()?;
    (!host.is_empty()).then_some(host)
}

fn decode_entities(raw: &str) -> String {
    raw.replace("&amp;", "&").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_ups_tracking_number_and_url_from_href() {
        let html = r#"<html><body><a href="https://www.ups.com/track?tracknum=1Z5R89390357567127&amp;loc=en_GB">Track package</a></body></html>"#;
        let got = extract(Some(html));
        assert_eq!(got.carrier.as_deref(), Some("ups"));
        assert_eq!(got.tracking.len(), 1);
        assert_eq!(got.tracking[0].number, "1Z5R89390357567127");
        assert!(got
            .tracking_url
            .as_deref()
            .is_some_and(|u| u.contains("1Z5R89390357567127")));
    }

    #[test]
    fn extracts_shipment_id_for_multi_parcel_splitting() {
        let html =
            r#"<a href="https://shop.example/orders/48210/shipments/SHP99201">Track shipment</a>"#;
        let got = extract(Some(html));
        assert_eq!(got.shipment_id.as_deref(), Some("SHP99201"));
        assert!(got.tracking_url.is_some());
    }

    #[test]
    fn ignores_privacy_and_app_download_links() {
        let html = r#"
            <a href="https://www.dpd.co.uk/dpo-privacy-notice-1.jsp">Privacy</a>
            <a href="https://www.dpd.co.uk/lp/yourdpd/index.html">Get the app</a>
            <a href="https://www.dpd.co.uk/d/6d8GV7Uefmfp">Track parcel</a>
        "#;
        let got = extract(Some(html));
        assert_eq!(
            got.tracking_url.as_deref(),
            Some("https://www.dpd.co.uk/d/6d8GV7Uefmfp")
        );
    }

    #[test]
    fn fedex_and_4px_links_are_not_filtered_as_x_com() {
        let html = r#"
            <a href="https://x.com/somebrand">Follow us</a>
            <a href="https://www.fedex.com/fedextrack/?trknbr=1Z5R89390357567127">Track on FedEx</a>
            <a href="https://track.4px.com/#/result/0/4PX3001234567890CN">Track 4PX</a>
        "#;
        let got = extract(Some(html));
        assert_eq!(got.carrier.as_deref(), Some("fedex"));
        assert!(got
            .tracking_url
            .as_deref()
            .is_some_and(|u| u.contains("fedex.com")));
        assert!(got
            .tracking
            .iter()
            .any(|t| t.number == "1Z5R89390357567127"));
    }
}
