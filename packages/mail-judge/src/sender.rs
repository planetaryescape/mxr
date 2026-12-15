use crate::address::role_address;
use crate::Email;
use std::collections::HashSet;

const REPEATS_FROM: usize = 5;

/// True when a sender's recent subjects follow a few templates, as a system's
/// do: "Payment 1001", "Payment 1002". Give at least five subjects.
pub fn repeats_subjects<S: AsRef<str>>(subjects: &[S]) -> bool {
    let templates: HashSet<String> = subjects
        .iter()
        .map(|subject| subject_template(subject.as_ref()))
        .collect();
    subjects.len() >= REPEATS_FROM && templates.len() * 2 <= subjects.len()
}

/// Normalized subject with reply prefixes removed and numbers collapsed to `#`.
pub fn subject_template(subject: &str) -> String {
    let mut rest = subject.trim();
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(prefix) = ["re:", "fwd:", "fw:", "aw:"]
            .iter()
            .find(|prefix| lower.starts_with(*prefix))
        else {
            break;
        };
        rest = rest[prefix.len()..].trim_start();
    }
    let mut template = String::with_capacity(rest.len());
    let mut in_number = false;
    for c in rest.chars() {
        if c.is_ascii_digit() {
            if !in_number {
                template.push('#');
            }
            in_number = true;
        } else if in_number && matches!(c, '.' | ',') {
        } else {
            in_number = false;
            template.extend(c.to_lowercase());
        }
    }
    template.split_whitespace().collect::<Vec<_>>().join(" ")
}

const FREE_MAIL: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "fastmail.com",
    "hey.com",
    "msn.com",
    "web.de",
    "t-online.de",
    "orange.fr",
    "free.fr",
    "laposte.net",
    "wanadoo.fr",
    "libero.it",
    "uol.com.br",
    "btinternet.com",
    "ziggo.nl",
    "kpnmail.nl",
    "mweb.co.za",
    "qq.com",
    "163.com",
    "docomo.ne.jp",
];

const FREE_MAIL_BRANDS: &[&str] = &["yahoo", "hotmail", "outlook", "live", "gmx", "aol"];

pub(crate) fn free_mail(domain: &str) -> bool {
    let domain = domain.to_ascii_lowercase();
    if FREE_MAIL.contains(&domain.as_str()) {
        return true;
    }
    let Some((brand, suffix)) = domain.split_once('.') else {
        return false;
    };
    FREE_MAIL_BRANDS.contains(&brand)
        && suffix.split('.').count() <= 2
        && suffix.split('.').all(|label| label.len() <= 3)
}

fn first_name(from_name: &str) -> Option<String> {
    let name: String = from_name
        .trim_matches(['"', '\'', ' '])
        .chars()
        .take_while(|c| c.is_alphabetic() || matches!(c, '-' | '\''))
        .collect::<String>()
        .to_lowercase();
    (name.chars().count() >= 2).then_some(name)
}

fn personal_name(email: &Email<'_>) -> Option<String> {
    let domain = email
        .from_address
        .split_once('@')
        .map_or("", |(_, domain)| domain)
        .to_lowercase();
    first_name(email.from_name)
        .filter(|name| !organisation_word(name))
        .filter(|name| free_mail(&domain) || !domain.split('.').any(|label| label.contains(name)))
}

pub(crate) fn named_after_sender(email: &Email<'_>) -> bool {
    let local = email
        .from_address
        .split('@')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    !role_address(email.from_address)
        && personal_name(email).is_some_and(|name| {
            local
                .split(|c: char| !c.is_alphabetic())
                .any(|word| word == name)
        })
}

const ORGANISATION_WORDS: &str =
    "the|team|support|soporte|billing|communications|facilities|people|marketing|events|\
     deals|offers|committee|customer|centre|center|clinic|group|labs|digest|weekly|daily|\
     journal|magazine|service|services|notifications|office|department|hr|care|accounts|\
     admin|newsletter|news|alerts|bank|school|council|university|club|association|store|shop|\
     kundenservice|klantenservice|équipe|equipo|equipe|practice|surgery|dental|dentist|\
     dentistry|dentists|vets|vet|veterinary|pharmacy|chemist|hospital|opticians|physio|\
     library|libraries|museum|theatre|cinema|gallery|church|parish|society|trust|foundation|\
     charity|nursery|academy|college|schoolbag|housing|lettings|properties|property|estates|\
     estate|residents|insurance|energy|water|gas|electric|broadband|mobile|motors|garage|\
     heating|plumbing|electrical|builders|cleaning|gardens|nurseries|hotel|inn|lodge|bistro|\
     restaurant|cafe|coffee|bakery|brewery|books|stores|market|foods|kitchen|fashion|\
     clothing|sports|gym|fitness|studio|travel|holidays|airlines|airways|railway|rail|taxis|\
     cars|parking|delivery|couriers|logistics|express|post|solutions|systems|software|\
     technologies|tech|digital|media|press|gazette|times|review|bulletin|updates|update|\
     orders|order|reservations|bookings|booking|payments|payroll|finance|accounting|\
     accountants|solicitors|legal|law|consulting|partners|holdings|ltd|limited|plc|inc|llc|\
     llp|gmbh|ag|kg|ug|bv|nv|sa|sarl|sas|srl|lda|ltda|spa|ab|oy|pty|planning|licensing|tax|\
     revenue|reception|helpdesk|desk|administrator|administration|mailer|system|praxis|\
     apotheke|schule|verein|stadtwerke|sparkasse|versicherung|krankenkasse|gemeinde|\
     hausverwaltung|stadtbibliothek|autohaus|bäckerei|buchhandlung|werkstatt|cabinet|\
     pharmacie|mairie|école|ecole|banque|assurance|syndic|boutique|épicerie|librairie|\
     clínica|clinica|farmacia|farmácia|colegio|colégio|escola|escuela|ayuntamiento|câmara|\
     banco|seguros|condomínio|condominio|tienda|loja|biblioteca|gemeente|apotheek|huisarts|\
     huisartsenpraktijk|tandarts|tandartspraktijk|bibliotheek|verzekeringen|winkel|skole|\
     bibliotek|comune|scuola|assicurazioni|negozio|libreria|munisipaliteit|skool|apteek|\
     kliniek|universiteit|universität|université|universidad|universidade|app|hq|crew|staff|\
     info|kundendienst|buchhaltung|rechnung|vereniging|bond";

fn organisation_word(word: &str) -> bool {
    ORGANISATION_WORDS.split('|').any(|known| known == word)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SenderName {
    Missing,
    Person,
    PersonAtOrganisation,
    Organisation,
    Unclear,
}

const AT_ORGANISATION: &[&str] = &[
    " from ",
    " at ",
    " @ ",
    " von ",
    " bei ",
    " de chez ",
    " chez ",
    " van ",
    " bij ",
    " via ",
    " | ",
    " (",
    ", ",
];

pub(crate) fn sender_name(email: &Email<'_>) -> SenderName {
    let name = email
        .from_name
        .trim_matches(['"', '\'', ' '])
        .to_lowercase();
    let (local, domain) = email
        .from_address
        .split_once('@')
        .unwrap_or((email.from_address, ""));
    if name.is_empty() || name.contains('@') {
        return SenderName::Missing;
    }
    let organisation = |part: &str| {
        let squeezed: String = part.chars().filter(|c| c.is_alphanumeric()).collect();
        let labels = || {
            domain
                .split('.')
                .rev()
                .skip(1)
                .map(|label| label.replace('-', ""))
        };
        let words = || {
            part.split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.chars().count() >= 4)
        };
        part.split(|c: char| !c.is_alphanumeric())
            .any(organisation_word)
            || !free_mail(domain)
                && labels().any(|label| {
                    label.len() >= 4 && squeezed.contains(&label)
                        || words().any(|word| label.contains(word))
                })
    };
    let first = name.split(' ').next().unwrap_or_default();
    let brand = domain
        .split('.')
        .any(|label| first.len() >= 4 && label.contains(first));
    let own_domain = !first.is_empty()
        && !brand
        && !name
            .split(|c: char| !c.is_alphanumeric())
            .any(organisation_word)
        && local
            .to_lowercase()
            .split(|c: char| !c.is_alphabetic())
            .any(|word| word == first);
    let split = AT_ORGANISATION
        .iter()
        .filter_map(|joint| name.split_once(joint))
        .min_by_key(|(before, _)| before.len());
    if let Some((before, _)) = split {
        return if organisation(before) {
            SenderName::Organisation
        } else {
            SenderName::PersonAtOrganisation
        };
    }
    if organisation(&name) && !own_domain {
        return SenderName::Organisation;
    }
    let words = name.split_whitespace().count();
    if (2..=4).contains(&words)
        && !name.contains(|c: char| c.is_ascii_digit() || "&|/:".contains(c))
    {
        SenderName::Person
    } else {
        SenderName::Unclear
    }
}

pub(crate) fn minted_address(email: &str) -> bool {
    let local = email.split('@').next().unwrap_or_default();
    local.chars().filter(char::is_ascii_digit).count() >= 6
}

pub(crate) fn signed_by_sender(email: &Email<'_>, text: &str) -> bool {
    let Some(name) = personal_name(email) else {
        return false;
    };
    text.lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .take(12)
        .any(|line| {
            let words: Vec<_> = line
                .split(|c: char| !c.is_alphabetic())
                .filter(|word| !word.is_empty())
                .collect();
            words.len() <= 5
                && words.contains(&name.as_str())
                && !words.contains(&"team")
                && !line.contains(['@', '©'])
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sender_name_says_person_or_organisation() {
        for (from_name, email, expected) in [
            ("Tom Hayes", "tom@hayes.example", SenderName::Person),
            (
                "Earwig Audiobooks",
                "earwig@listen.earwigaudio.example",
                SenderName::Organisation,
            ),
            (
                "Priya Raman",
                "p.raman@northlight.example",
                SenderName::Person,
            ),
            (
                "Beckside Vets",
                "info@becksidevets.example",
                SenderName::Organisation,
            ),
            (
                "Apotheek De Linde",
                "apotheek@delinde.example",
                SenderName::Organisation,
            ),
            (
                "Nina from Parchment",
                "nina@parchmentforms.example",
                SenderName::PersonAtOrganisation,
            ),
            (
                "Parchment (Billing)",
                "nina@parchment.example",
                SenderName::Organisation,
            ),
            ("", "orders@shop.example", SenderName::Missing),
        ] {
            let sender = Email {
                from_name,
                from_address: email,
                ..Email::default()
            };
            assert_eq!(sender_name(&sender), expected, "{from_name} <{email}>");
        }
    }
}
