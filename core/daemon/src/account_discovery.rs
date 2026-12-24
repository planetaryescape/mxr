use async_trait::async_trait;
use mxr_protocol::{
    AccountDiscoveryData, AccountDiscoverySourceData, DiscoveredProviderData, DiscoveredServerData,
    TlsMode,
};
use mxr_reading::fetch::{fetch_bytes, FetchPolicy};
use quick_xml::events::Event;
use std::time::Duration;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(4);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_SETTINGS_BYTES: usize = 256 * 1024;
const PROVIDER_DATABASE: &str = "https://autoconfig.thunderbird.net/v1.1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SrvRecord {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    pub target: String,
}

#[async_trait]
pub(crate) trait DiscoveryLookup: Send + Sync {
    async fn mail_hosts(&self, domain: &str) -> Vec<String>;
    async fn services(&self, name: &str) -> Vec<SrvRecord>;
    async fn settings(&self, url: &str) -> Option<String>;
}

pub(crate) struct NetworkLookup {
    resolver: Option<hickory_resolver::TokioResolver>,
}

impl NetworkLookup {
    pub(crate) fn new() -> Self {
        let resolver = hickory_resolver::TokioResolver::builder_tokio()
            .and_then(|mut builder| {
                builder.options_mut().timeout = Duration::from_secs(2);
                builder.options_mut().attempts = 1;
                builder.build()
            })
            .map_err(|error| tracing::debug!("mail settings lookup has no DNS: {error}"))
            .ok();
        Self { resolver }
    }
}

#[async_trait]
impl DiscoveryLookup for NetworkLookup {
    async fn mail_hosts(&self, domain: &str) -> Vec<String> {
        let Some(resolver) = &self.resolver else {
            return Vec::new();
        };
        let Ok(found) = resolver.mx_lookup(format!("{domain}.")).await else {
            return Vec::new();
        };
        let mut hosts: Vec<(u16, String)> = found
            .answers()
            .iter()
            .filter_map(|record| match &record.data {
                hickory_resolver::proto::rr::RData::MX(mx) => {
                    Some((mx.preference, dns_name(&mx.exchange.to_ascii())))
                }
                _ => None,
            })
            .collect();
        hosts.sort();
        hosts.into_iter().map(|(_, host)| host).collect()
    }

    async fn services(&self, name: &str) -> Vec<SrvRecord> {
        let Some(resolver) = &self.resolver else {
            return Vec::new();
        };
        let Ok(found) = resolver.srv_lookup(format!("{name}.")).await else {
            return Vec::new();
        };
        found
            .answers()
            .iter()
            .filter_map(|record| match &record.data {
                hickory_resolver::proto::rr::RData::SRV(srv) => Some(SrvRecord {
                    priority: srv.priority,
                    weight: srv.weight,
                    port: srv.port,
                    target: dns_name(&srv.target.to_ascii()),
                }),
                _ => None,
            })
            .collect()
    }

    async fn settings(&self, url: &str) -> Option<String> {
        let policy = FetchPolicy::for_mail_settings(MAX_SETTINGS_BYTES, LOOKUP_TIMEOUT);
        match fetch_bytes(url, &policy).await {
            Ok(fetched) => String::from_utf8(fetched.bytes).ok(),
            Err(error) => {
                tracing::debug!("no mail settings at {url}: {error}");
                None
            }
        }
    }
}

fn dns_name(raw: &str) -> String {
    raw.trim_end_matches('.').to_ascii_lowercase()
}

struct Address {
    email: String,
    local: String,
    domain: String,
}

fn parse_address(raw: &str) -> Result<Address, String> {
    let invalid = || "Enter a full email address, such as you@example.com.".to_string();
    let email = raw.trim();
    let (local, domain) = email.rsplit_once('@').ok_or_else(invalid)?;
    if local.is_empty() || local.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    match url::Host::parse(domain) {
        Ok(url::Host::Domain(domain)) if is_public_name(&domain) => Ok(Address {
            email: email.to_string(),
            local: local.to_string(),
            domain,
        }),
        _ => Err(invalid()),
    }
}

fn is_public_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        && labels.last().is_some_and(|top| {
            !matches!(*top, "localhost" | "local" | "internal")
                && !top.chars().all(|c| c.is_ascii_digit())
        })
}

pub(crate) async fn discover(
    email: &str,
    lookup: &dyn DiscoveryLookup,
) -> Result<AccountDiscoveryData, String> {
    let address = parse_address(email)?;
    if let Some(provider) = provider_for_domain(&address.domain) {
        return Ok(known(
            &address,
            provider,
            AccountDiscoverySourceData::KnownDomain,
        ));
    }
    let found = tokio::time::timeout(DISCOVERY_TIMEOUT, look_up(&address, lookup))
        .await
        .unwrap_or_default();
    Ok(found.unwrap_or(AccountDiscoveryData {
        provider: DiscoveredProviderData::Unknown,
        source: AccountDiscoverySourceData::NotFound,
        imap: None,
        smtp: None,
    }))
}

async fn look_up(address: &Address, lookup: &dyn DiscoveryLookup) -> Option<AccountDiscoveryData> {
    let domain = &address.domain;
    let mail_hosts = lookup.mail_hosts(domain).await;
    if let Some(provider) = mail_hosts
        .iter()
        .find_map(|host| provider_for_mail_host(host))
    {
        return Some(known(
            address,
            provider,
            AccountDiscoverySourceData::MailServer,
        ));
    }

    let autoconfig_host = format!("https://autoconfig.{domain}/mail/config-v1.1.xml");
    let well_known = format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml");
    let (from_host, from_well_known) = tokio::join!(
        lookup.settings(&autoconfig_host),
        lookup.settings(&well_known)
    );
    if let Some(found) = [from_host, from_well_known]
        .into_iter()
        .flatten()
        .find_map(|xml| servers_from_xml(&xml, address))
    {
        return Some(servers(found, AccountDiscoverySourceData::Domain));
    }

    let database = format!("{PROVIDER_DATABASE}/{domain}");
    let (from_database, from_dns) = tokio::join!(
        lookup.settings(&database),
        servers_from_dns(address, lookup)
    );
    if let Some(found) = from_database.and_then(|xml| servers_from_xml(&xml, address)) {
        return Some(servers(found, AccountDiscoverySourceData::ProviderDatabase));
    }
    if let Some(found) = from_dns {
        return Some(servers(found, AccountDiscoverySourceData::Domain));
    }

    let mail_domain = mail_hosts
        .first()
        .and_then(|host| psl::domain_str(host))
        .filter(|mail_domain| mail_domain != domain && is_public_name(mail_domain))?;
    let xml = lookup
        .settings(&format!("{PROVIDER_DATABASE}/{mail_domain}"))
        .await?;
    servers_from_xml(&xml, address)
        .map(|found| servers(found, AccountDiscoverySourceData::ProviderDatabase))
}

type ServerPair = (DiscoveredServerData, DiscoveredServerData);

fn servers((imap, smtp): ServerPair, source: AccountDiscoverySourceData) -> AccountDiscoveryData {
    AccountDiscoveryData {
        provider: DiscoveredProviderData::Imap,
        source,
        imap: Some(imap),
        smtp: Some(smtp),
    }
}

fn known(
    address: &Address,
    provider: DiscoveredProviderData,
    source: AccountDiscoverySourceData,
) -> AccountDiscoveryData {
    let server = |host: &str, port, tls_mode, username: &str| {
        Some(DiscoveredServerData {
            host: host.to_string(),
            port,
            tls_mode,
            username: username.to_string(),
        })
    };
    let (imap, smtp) = match provider {
        DiscoveredProviderData::Icloud => {
            let imap_username = if is_icloud_domain(&address.domain) {
                &address.local
            } else {
                &address.email
            };
            (
                server("imap.mail.me.com", 993, TlsMode::Implicit, imap_username),
                server("smtp.mail.me.com", 587, TlsMode::Starttls, &address.email),
            )
        }
        DiscoveredProviderData::Fastmail => (
            server("imap.fastmail.com", 993, TlsMode::Implicit, &address.email),
            server("smtp.fastmail.com", 587, TlsMode::Starttls, &address.email),
        ),
        _ => (None, None),
    };
    AccountDiscoveryData {
        provider,
        source,
        imap,
        smtp,
    }
}

fn is_icloud_domain(domain: &str) -> bool {
    matches!(domain, "icloud.com" | "me.com" | "mac.com")
}

fn provider_for_domain(domain: &str) -> Option<DiscoveredProviderData> {
    let label = domain.split('.').next().unwrap_or_default();
    if matches!(domain, "gmail.com" | "googlemail.com") {
        Some(DiscoveredProviderData::Gmail)
    } else if is_icloud_domain(domain) {
        Some(DiscoveredProviderData::Icloud)
    } else if matches!(domain, "fastmail.com" | "fastmail.fm") {
        Some(DiscoveredProviderData::Fastmail)
    } else if domain == "msn.com"
        || (matches!(label, "outlook" | "hotmail" | "live")
            && psl::suffix_str(domain)
                .is_some_and(|suffix| domain.len() == label.len() + 1 + suffix.len()))
    {
        Some(DiscoveredProviderData::OutlookPersonal)
    } else {
        None
    }
}

fn provider_for_mail_host(host: &str) -> Option<DiscoveredProviderData> {
    let under = |parent: &str| {
        host.strip_suffix(parent)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    if under("google.com") || under("googlemail.com") {
        Some(DiscoveredProviderData::Gmail)
    } else if under("olc.protection.outlook.com") {
        Some(DiscoveredProviderData::OutlookPersonal)
    } else if under("mail.protection.outlook.com") || under("mx.microsoft") {
        Some(DiscoveredProviderData::OutlookWork)
    } else if under("mail.icloud.com") {
        Some(DiscoveredProviderData::Icloud)
    } else if under("messagingengine.com") {
        Some(DiscoveredProviderData::Fastmail)
    } else {
        None
    }
}

async fn servers_from_dns(address: &Address, lookup: &dyn DiscoveryLookup) -> Option<ServerPair> {
    let imaps = format!("_imaps._tcp.{}", address.domain);
    let submissions = format!("_submissions._tcp.{}", address.domain);
    let submission = format!("_submission._tcp.{}", address.domain);
    let (imaps, submissions, submission) = tokio::join!(
        lookup.services(&imaps),
        lookup.services(&submissions),
        lookup.services(&submission)
    );
    let imap = best_service(imaps, TlsMode::Implicit, address)?;
    let smtp = best_service(submissions, TlsMode::Implicit, address)
        .or_else(|| best_service(submission, TlsMode::Starttls, address))?;
    Some((imap, smtp))
}

fn best_service(
    records: Vec<SrvRecord>,
    tls_mode: TlsMode,
    address: &Address,
) -> Option<DiscoveredServerData> {
    records
        .into_iter()
        .filter(|record| record.port != 0 && is_public_name(&record.target))
        .min_by_key(|record| (record.priority, std::cmp::Reverse(record.weight)))
        .map(|record| DiscoveredServerData {
            host: record.target,
            port: record.port,
            tls_mode,
            username: address.email.clone(),
        })
}

#[derive(Default)]
struct ServerEntry {
    kind: String,
    host: String,
    port: String,
    socket: String,
    username: String,
    authentication: Vec<String>,
}

fn servers_from_xml(xml: &str, address: &Address) -> Option<ServerPair> {
    let entries = parse_entries(xml)?;
    let pick = |kind: &str| {
        entries
            .iter()
            .filter(|entry| entry.kind == kind)
            .find_map(|entry| usable_server(entry, address))
    };
    Some((pick("imap")?, pick("smtp")?))
}

fn parse_entries(xml: &str) -> Option<Vec<ServerEntry>> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut entries = Vec::new();
    let mut current: Option<ServerEntry> = None;
    let mut field: Option<String> = None;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => {
                let name = tag.local_name().as_ref().to_string();
                if matches!(name.as_str(), "incomingServer" | "outgoingServer") {
                    let kind = tag
                        .try_get_attribute("type")
                        .ok()
                        .flatten()
                        .map(|value| value.value.to_ascii_lowercase())
                        .unwrap_or_default();
                    current = Some(ServerEntry {
                        kind,
                        ..ServerEntry::default()
                    });
                    field = None;
                } else if current.is_some() {
                    field = Some(name);
                }
            }
            Event::Text(text) => {
                if let (Some(entry), Some(field)) = (current.as_mut(), field.as_deref()) {
                    let value = text.trim().to_string();
                    match field {
                        "hostname" => entry.host.push_str(&value),
                        "port" => entry.port.push_str(&value),
                        "socketType" => entry.socket.push_str(&value),
                        "username" => entry.username.push_str(&value),
                        "authentication" if !value.is_empty() => entry.authentication.push(value),
                        _ => {}
                    }
                }
            }
            Event::End(tag) => {
                field = None;
                if matches!(
                    tag.local_name().as_ref(),
                    "incomingServer" | "outgoingServer"
                ) {
                    entries.extend(current.take());
                }
            }
            Event::Eof => return Some(entries),
            _ => {}
        }
    }
}

fn usable_server(entry: &ServerEntry, address: &Address) -> Option<DiscoveredServerData> {
    let tls_mode = match entry.socket.to_ascii_uppercase().as_str() {
        "SSL" => TlsMode::Implicit,
        "STARTTLS" => TlsMode::Starttls,
        _ => return None,
    };
    let takes_password = entry.authentication.is_empty()
        || entry
            .authentication
            .iter()
            .any(|method| matches!(method.as_str(), "password-cleartext" | "plain"));
    if !takes_password {
        return None;
    }
    let host = fill(&entry.host, address).to_ascii_lowercase();
    let port = entry.port.parse::<u16>().ok().filter(|port| *port != 0)?;
    let username = if entry.username.is_empty() {
        address.email.clone()
    } else {
        fill(&entry.username, address)
    };
    is_public_name(&host).then_some(DiscoveredServerData {
        host,
        port,
        tls_mode,
        username,
    })
}

fn fill(template: &str, address: &Address) -> String {
    template
        .replace("%EMAILADDRESS%", &address.email)
        .replace("%EMAILLOCALPART%", &address.local)
        .replace("%EMAILDOMAIN%", &address.domain)
}

#[cfg(test)]
mod tests {
    #![expect(clippy::unwrap_used, reason = "tests unwrap fixture results")]

    use super::*;
    use parking_lot::Mutex;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeLookup {
        mail_hosts: HashMap<String, Vec<String>>,
        services: HashMap<String, Vec<SrvRecord>>,
        settings: HashMap<String, String>,
        asked: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl DiscoveryLookup for FakeLookup {
        async fn mail_hosts(&self, domain: &str) -> Vec<String> {
            self.asked.lock().push(domain.to_string());
            self.mail_hosts.get(domain).cloned().unwrap_or_default()
        }
        async fn services(&self, name: &str) -> Vec<SrvRecord> {
            self.asked.lock().push(name.to_string());
            self.services.get(name).cloned().unwrap_or_default()
        }
        async fn settings(&self, url: &str) -> Option<String> {
            self.asked.lock().push(url.to_string());
            self.settings.get(url).cloned()
        }
    }

    fn config(incoming: &str, outgoing: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><clientConfig version=\"1.1\"><emailProvider id=\"x\">{incoming}{outgoing}</emailProvider><webMail><loginPageInfo><username>%EMAILADDRESS%</username></loginPageInfo></webMail></clientConfig>"
        )
    }

    fn entry(tag: &str, kind: &str, host: &str, port: u16, socket: &str, auth: &str) -> String {
        format!(
            "<{tag} type=\"{kind}\">\n <hostname>{host}</hostname>\n <port>{port}</port>\n <socketType>{socket}</socketType>\n <authentication>{auth}</authentication>\n <username>%EMAILLOCALPART%</username>\n</{tag}>"
        )
    }

    fn mail_host(domain: &str, host: &str) -> FakeLookup {
        FakeLookup {
            mail_hosts: HashMap::from([(domain.to_string(), vec![host.to_string()])]),
            ..FakeLookup::default()
        }
    }

    #[tokio::test]
    async fn well_known_domains_need_no_lookup() {
        for (email, provider) in [
            ("a@gmail.com", DiscoveredProviderData::Gmail),
            ("a@Hotmail.co.uk", DiscoveredProviderData::OutlookPersonal),
            ("a@live.com", DiscoveredProviderData::OutlookPersonal),
            ("a@icloud.com", DiscoveredProviderData::Icloud),
            ("a@fastmail.com", DiscoveredProviderData::Fastmail),
        ] {
            let lookup = FakeLookup::default();
            let found = discover(email, &lookup).await.unwrap();
            assert_eq!(found.provider, provider, "{email}");
            assert!(lookup.asked.lock().is_empty(), "{email}");
        }
    }

    #[tokio::test]
    async fn a_company_called_live_is_not_a_microsoft_mailbox() {
        let found = discover("a@live.example.com", &FakeLookup::default())
            .await
            .unwrap();
        assert_eq!(found.provider, DiscoveredProviderData::Unknown);
    }

    #[tokio::test]
    async fn a_custom_domain_is_recognised_by_where_its_mail_goes() {
        for (host, provider) in [
            ("aspmx.l.google.com", DiscoveredProviderData::Gmail),
            (
                "acme-example.mail.protection.outlook.com",
                DiscoveredProviderData::OutlookWork,
            ),
            (
                "acme-example.a-v1.mx.microsoft",
                DiscoveredProviderData::OutlookWork,
            ),
            ("mx01.mail.icloud.com", DiscoveredProviderData::Icloud),
            (
                "in1-smtp.messagingengine.com",
                DiscoveredProviderData::Fastmail,
            ),
        ] {
            let found = discover("jo@acme.example", &mail_host("acme.example", host))
                .await
                .unwrap();
            assert_eq!(found.provider, provider, "{host}");
            assert_eq!(found.source, AccountDiscoverySourceData::MailServer);
        }
        let lookalike = mail_host("acme.example", "mx.notgoogle.com");
        assert_eq!(
            discover("jo@acme.example", &lookalike)
                .await
                .unwrap()
                .provider,
            DiscoveredProviderData::Unknown
        );
    }

    #[tokio::test]
    async fn icloud_signs_in_to_imap_with_the_short_name_only_on_apple_domains() {
        let apple = discover("jane@icloud.com", &FakeLookup::default())
            .await
            .unwrap();
        assert_eq!(apple.imap.unwrap().username, "jane");
        assert_eq!(apple.smtp.unwrap().username, "jane@icloud.com");
        let custom = discover(
            "jane@acme.example",
            &mail_host("acme.example", "mx01.mail.icloud.com"),
        )
        .await
        .unwrap();
        assert_eq!(custom.imap.unwrap().username, "jane@acme.example");
    }

    #[tokio::test]
    async fn published_settings_skip_servers_mxr_cannot_use_safely() {
        let incoming = [
            entry(
                "incomingServer",
                "pop3",
                "pop.acme.example",
                995,
                "SSL",
                "password-cleartext",
            ),
            entry(
                "incomingServer",
                "imap",
                "clear.acme.example",
                143,
                "plain",
                "password-cleartext",
            ),
            entry(
                "incomingServer",
                "imap",
                "oauth.acme.example",
                993,
                "SSL",
                "OAuth2",
            ),
            entry(
                "incomingServer",
                "imap",
                "127.0.0.1",
                993,
                "SSL",
                "password-cleartext",
            ),
            entry(
                "incomingServer",
                "imap",
                "imap.%EMAILDOMAIN%",
                993,
                "SSL",
                "password-cleartext",
            ),
        ]
        .concat();
        let outgoing = entry(
            "outgoingServer",
            "smtp",
            "smtp.acme.example",
            587,
            "STARTTLS",
            "password-cleartext",
        );
        let lookup = FakeLookup {
            settings: HashMap::from([(
                "https://autoconfig.acme.example/mail/config-v1.1.xml".to_string(),
                config(&incoming, &outgoing),
            )]),
            ..FakeLookup::default()
        };
        let found = discover("jo@acme.example", &lookup).await.unwrap();
        assert_eq!(found.provider, DiscoveredProviderData::Imap);
        assert_eq!(found.source, AccountDiscoverySourceData::Domain);
        assert_eq!(
            found.imap.unwrap(),
            DiscoveredServerData {
                host: "imap.acme.example".into(),
                port: 993,
                tls_mode: TlsMode::Implicit,
                username: "jo".into(),
            }
        );
        let smtp = found.smtp.unwrap();
        assert_eq!((smtp.port, smtp.tls_mode), (587, TlsMode::Starttls));
    }

    #[tokio::test]
    async fn lookups_never_carry_the_mailbox_name() {
        let lookup = mail_host("acme.example", "mx.host.example");
        discover("secret.name@acme.example", &lookup).await.unwrap();
        let asked = lookup.asked.lock();
        assert!(asked.iter().any(|name| name.starts_with(PROVIDER_DATABASE)));
        assert!(
            asked.iter().all(|name| !name.contains("secret")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn service_records_fill_in_when_no_settings_are_published() {
        let record = |priority, port, target: &str| SrvRecord {
            priority,
            weight: 1,
            port,
            target: target.to_string(),
        };
        let lookup = FakeLookup {
            services: HashMap::from([
                (
                    "_imaps._tcp.acme.example".to_string(),
                    vec![
                        record(20, 993, "backup.acme.example"),
                        record(10, 993, "imap.acme.example"),
                    ],
                ),
                (
                    "_submissions._tcp.acme.example".to_string(),
                    vec![record(0, 0, "")],
                ),
                (
                    "_submission._tcp.acme.example".to_string(),
                    vec![record(0, 587, "smtp.acme.example")],
                ),
            ]),
            ..FakeLookup::default()
        };
        let found = discover("jo@acme.example", &lookup).await.unwrap();
        assert_eq!(found.imap.unwrap().host, "imap.acme.example");
        assert_eq!(found.smtp.unwrap().tls_mode, TlsMode::Starttls);
    }

    #[tokio::test]
    async fn a_hosted_domain_uses_its_mail_hosts_published_settings() {
        let mut lookup = mail_host("acme.example", "mx1.hosting.com");
        lookup.settings.insert(
            format!("{PROVIDER_DATABASE}/hosting.com"),
            config(
                &entry(
                    "incomingServer",
                    "imap",
                    "imap.hosting.com",
                    993,
                    "SSL",
                    "password-cleartext",
                ),
                &entry(
                    "outgoingServer",
                    "smtp",
                    "smtp.hosting.com",
                    465,
                    "SSL",
                    "password-cleartext",
                ),
            ),
        );
        let found = discover("jo@acme.example", &lookup).await.unwrap();
        assert_eq!(found.source, AccountDiscoverySourceData::ProviderDatabase);
        assert_eq!(found.imap.unwrap().host, "imap.hosting.com");
    }

    #[tokio::test]
    async fn broken_settings_and_bad_addresses_do_not_guess() {
        let lookup = FakeLookup {
            settings: HashMap::from([(
                format!("{PROVIDER_DATABASE}/acme.example"),
                "<clientConfig><incomingServer type=\"imap\"></oops>".to_string(),
            )]),
            ..FakeLookup::default()
        };
        assert_eq!(
            discover("jo@acme.example", &lookup).await.unwrap().source,
            AccountDiscoverySourceData::NotFound
        );
        for email in [
            "jo",
            "@acme.example",
            "jo@",
            "jo@localhost",
            "jo@127.0.0.1",
            "j o@acme.example",
        ] {
            assert!(discover(email, &lookup).await.is_err(), "{email}");
        }
    }
}
