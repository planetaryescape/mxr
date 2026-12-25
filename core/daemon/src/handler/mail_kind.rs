use mail_judge::{
    address_hint, no_reply_address, role_address, AddressHint, Cue, Pile, Reason, Sign,
};
use mxr_protocol::{KindRuleData, MailKindData, ModeKindData, SenderKindData};
use mxr_store::{DeskContact, ScreenerDisposition};
use once_cell::sync::Lazy;
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SenderKind {
    Person,
    List,
    Automated,
    Denied,
}

impl SenderKind {
    pub(super) const fn to_data(self) -> SenderKindData {
        match self {
            Self::Person => SenderKindData::People,
            Self::List => SenderKindData::Reading,
            Self::Automated => SenderKindData::PaperTrail,
            Self::Denied => SenderKindData::ScreenedOut,
        }
    }
}

pub(super) const fn is_kept_in_messages(classification: Classification) -> bool {
    matches!(classification.kind, SenderKind::Person)
        && matches!(
            classification.rule,
            KindRuleData::CustomRule | KindRuleData::Moved | KindRuleData::Decision
        )
}

#[cfg(test)]
pub(super) fn kept_in_messages(signals: &KindSignals<'_>) -> bool {
    is_kept_in_messages(classify(signals))
}

pub(super) const fn kind_for_mode(mode: ModeKindData) -> Option<SenderKind> {
    match mode {
        ModeKindData::Messages => Some(SenderKind::Person),
        ModeKindData::Updates => Some(SenderKind::Automated),
        ModeKindData::Reading => Some(SenderKind::List),
        ModeKindData::Todo | ModeKindData::Archive => None,
    }
}

pub(super) fn kind_for_stored_mode(mode: &str) -> Option<SenderKind> {
    ModeKindData::parse(mode).and_then(kind_for_mode)
}

pub(super) const fn disposition_for(kind: SenderKindData) -> ScreenerDisposition {
    match kind {
        SenderKindData::People => ScreenerDisposition::Allow,
        SenderKindData::Reading => ScreenerDisposition::Feed,
        SenderKindData::PaperTrail => ScreenerDisposition::PaperTrail,
        SenderKindData::ScreenedOut => ScreenerDisposition::Deny,
    }
}

pub(super) const fn kind_for(disposition: ScreenerDisposition) -> Option<SenderKindData> {
    match disposition {
        ScreenerDisposition::Allow => Some(SenderKindData::People),
        ScreenerDisposition::Feed => Some(SenderKindData::Reading),
        ScreenerDisposition::PaperTrail => Some(SenderKindData::PaperTrail),
        ScreenerDisposition::Deny => Some(SenderKindData::ScreenedOut),
        ScreenerDisposition::Unknown => None,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SenderFacts {
    pub wrote_to: bool,
    pub templated: bool,
}

impl SenderFacts {
    pub(super) fn of(contact: Option<&DeskContact>) -> Self {
        let Some(contact) = contact else {
            return Self::default();
        };
        Self {
            wrote_to: contact.total_outbound > 0,
            templated: mail_judge::repeats_subjects(&contact.history.subjects),
        }
    }
}

pub(super) fn looks_automated(email: &str) -> bool {
    address_hint(email).is_some()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct KindSignals<'a> {
    pub assessment: Option<&'a mxr_core::assessment::MailAssessment>,
    pub evidence: &'a mxr_core::mail_evidence::MailEvidence,
    pub reply_request: bool,
    pub recipients: usize,
    pub email: &'a str,
    pub from_name: &'a str,
    pub subject: &'a str,
    pub has_list_id: bool,
    pub has_unsubscribe: bool,
    pub is_delivery: bool,
    pub is_invite: bool,
    pub sender: SenderFacts,
    pub decision: Option<ScreenerDisposition>,
    pub written_to: bool,
    pub addressed: bool,
    pub copied: bool,
    pub moved: Option<SenderKind>,
    pub treatment: Option<(SenderKind, &'a str)>,
    pub corrections: &'a [mail_judge::Correction],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Classification {
    pub kind: SenderKind,
    pub rule: KindRuleData,
    pub because: &'static str,
    pub sure: bool,
    also: Option<(SenderKind, KindRuleData, &'static str)>,
}

impl Classification {
    const fn settled(kind: SenderKind, rule: KindRuleData) -> Self {
        Self {
            kind,
            rule,
            because: "",
            sure: true,
            also: None,
        }
    }
}

pub(super) fn second_home(
    signals: &KindSignals<'_>,
    judged: Classification,
) -> Option<mxr_core::assessment::SecondHome> {
    let (kind, rule, because) = judged.also?;
    let home = match kind {
        SenderKind::Person if !signals.addressed => return None,
        SenderKind::Person => ModeKindData::Messages,
        SenderKind::Automated => ModeKindData::Updates,
        SenderKind::List => ModeKindData::Reading,
        SenderKind::Denied => return None,
    };
    Some(mxr_core::assessment::SecondHome {
        home: home.id().to_string(),
        rule: rule_name(rule),
        reason: reason(
            signals,
            Classification {
                kind,
                rule,
                because,
                sure: false,
                also: None,
            },
        ),
    })
}

pub(super) fn human_response(signals: &KindSignals<'_>) -> bool {
    let purpose = purpose_evidence(signals);
    let automatic = classify(&KindSignals {
        assessment: None,
        moved: None,
        decision: None,
        treatment: None,
        ..*signals
    });
    let correspondence =
        signals.evidence.headers.is_reply || signals.evidence.thread_correspondence;
    (automatic.kind == SenderKind::Person && (purpose.has_authored_text || correspondence))
        || (purpose.purpose == MessagePurpose::Informational && purpose.human_reply)
}

pub(super) fn is_list_or_promotional(signals: &KindSignals<'_>) -> bool {
    let automatic = classify(&KindSignals {
        assessment: None,
        moved: None,
        decision: None,
        treatment: None,
        ..*signals
    });
    matches!(automatic.kind, SenderKind::List | SenderKind::Denied)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MessagePurpose {
    Correspondence,
    Informational,
    BillingDocument,
    Unknown,
}

pub(super) fn observed_facts(signals: &KindSignals<'_>) -> mxr_core::assessment::AssessmentFacts {
    mxr_core::assessment::AssessmentFacts {
        sender_shape: if no_reply_address(signals.email) {
            "no-reply address"
        } else if role_address(signals.email) {
            "role address"
        } else if address_hint(signals.email).is_some() {
            "notifying or list address"
        } else {
            "person-like address"
        }
        .into(),
        has_list_id: signals.has_list_id,
        has_unsubscribe: signals.has_unsubscribe,
        auto_generated: signals.evidence.headers.auto_generated,
        bulk: signals.evidence.headers.bulk,
        templated_sender: signals.sender.templated,
        written_to: signals.written_to || signals.sender.wrote_to,
        body_cached: signals.evidence.written_text().is_some(),
        recipients: signals.recipients,
        addressed: signals.addressed,
    }
}

#[derive(Clone, Copy)]
struct PurposeEvidence {
    purpose: MessagePurpose,
    human_reply: bool,
    has_authored_text: bool,
}

fn authored_content(evidence: &mxr_core::mail_evidence::MailEvidence) -> String {
    let Some(text) = evidence.written_text() else {
        return String::new();
    };
    let earlier: Vec<_> = evidence
        .previous_text
        .as_deref()
        .map(|text| mxr_reader::EarlierMessage {
            text,
            same_author: false,
        })
        .into_iter()
        .collect();
    mxr_reader::authored_text(text, &earlier)
}

const AUTHORED_CACHE_LIMIT: usize = 256;
const AUTHORED_CACHE_BYTES: usize = 1024 * 1024;
const AUTHORED_CACHE_ENTRY_BYTES: usize = 64 * 1024;
const AUTHORED_CACHE_IDLE_TTL: std::time::Duration = std::time::Duration::from_secs(90);

#[derive(Default)]
struct AuthoredCache {
    texts: HashMap<u64, Arc<mail_judge::Text>>,
    bytes: usize,
    last_accessed: Option<std::time::Instant>,
}

impl AuthoredCache {
    fn get(&mut self, key: u64, now: std::time::Instant) -> Option<Arc<mail_judge::Text>> {
        let found = self.texts.get(&key).map(Arc::clone)?;
        self.last_accessed = Some(now);
        Some(found)
    }

    fn insert(&mut self, key: u64, text: Arc<mail_judge::Text>, now: std::time::Instant) {
        let size = text.size();
        if size > AUTHORED_CACHE_ENTRY_BYTES {
            return;
        }
        if self.texts.len() >= AUTHORED_CACHE_LIMIT || self.bytes + size > AUTHORED_CACHE_BYTES {
            *self = Self::default();
        }
        self.bytes += size;
        self.last_accessed = Some(now);
        if let Some(replaced) = self.texts.insert(key, text) {
            self.bytes -= replaced.size();
        }
    }

    fn evict_if_idle(&mut self, now: std::time::Instant) {
        if self
            .last_accessed
            .is_some_and(|at| now.saturating_duration_since(at) >= AUTHORED_CACHE_IDLE_TTL)
        {
            *self = Self::default();
        }
    }
}

static AUTHORED_CACHE: Lazy<Mutex<AuthoredCache>> =
    Lazy::new(|| Mutex::new(AuthoredCache::default()));

pub(super) fn evict_idle_authored_cache() {
    AUTHORED_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .evict_if_idle(std::time::Instant::now());
}

fn mail_text(evidence: &mxr_core::mail_evidence::MailEvidence) -> Arc<mail_judge::Text> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let html_sig = evidence.html_page.as_ref().map(|page| {
        (
            page.links,
            page.has_unsubscribe_link,
            page.has_hidden_text,
            page.layout_tables,
            page.tracking_pixels,
        )
    });
    (
        evidence.written_text(),
        evidence.previous_text.as_deref(),
        html_sig,
    )
        .hash(&mut hasher);
    let key = hasher.finish();
    let cached = AUTHORED_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key, std::time::Instant::now());
    if let Some(found) = cached {
        return found;
    }
    let authored = authored_content(evidence);
    let body = evidence.written_text().unwrap_or_default();
    let text = Arc::new(match &evidence.html_page {
        Some(html) => mail_judge::Text::read_html(&authored, body, html),
        None => mail_judge::Text::read(&authored, body),
    });
    AUTHORED_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, Arc::clone(&text), std::time::Instant::now());
    text
}

fn purpose_evidence(signals: &KindSignals<'_>) -> PurposeEvidence {
    let mail = mail_text(signals.evidence);
    let has_authored_text = !mail.authored().trim().is_empty();
    let stated = judged_email(signals, &signals.evidence.headers, &mail, &[])
        .purpose(&relationship(signals));
    let human_reply = (signals.evidence.headers.is_reply || signals.evidence.thread_correspondence)
        && has_authored_text
        && stated != Some(mail_judge::Purpose::BillingDocument)
        && !signals.evidence.headers.auto_generated
        && !signals.has_list_id
        && signals.evidence.headers.list_id.is_none()
        && !no_reply_address(signals.email)
        && !matches!(
            address_hint(signals.email),
            Some(AddressHint::NotifyingName | AddressHint::NotifyingDomain)
        );
    let purpose = match stated {
        Some(mail_judge::Purpose::BillingDocument) => MessagePurpose::BillingDocument,
        Some(mail_judge::Purpose::Informational) => MessagePurpose::Informational,
        _ if human_reply || signals.reply_request => MessagePurpose::Correspondence,
        _ => MessagePurpose::Unknown,
    };
    PurposeEvidence {
        purpose,
        human_reply,
        has_authored_text,
    }
}

fn directed_request(text: &str) -> bool {
    let Some(request) = [
        "can you ",
        "could you ",
        "would you ",
        "will you ",
        "please ",
    ]
    .iter()
    .find_map(|prefix| text.strip_prefix(*prefix)) else {
        return false;
    };
    [
        "reply",
        "respond",
        "confirm",
        "review",
        "send",
        "share",
        "decide",
        "choose",
        "approve",
        "check",
        "tell me",
        "provide",
        "let me know",
    ]
    .iter()
    .any(|verb| {
        request
            .strip_prefix(*verb)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '?', '.', '!']))
    })
}

fn without_greeting(text: &str) -> &str {
    [
        "good morning ",
        "good afternoon ",
        "good evening ",
        "hi ",
        "hello ",
        "hey ",
        "dear ",
    ]
    .iter()
    .find_map(|prefix| text.strip_prefix(*prefix))
    .unwrap_or(text)
    .trim_start_matches('@')
}

fn without_bare_greeting(text: &str) -> &str {
    for greeting in [
        "good morning",
        "good afternoon",
        "good evening",
        "hope you're well",
        "hope you are well",
        "hope all is well",
        "i hope you're well",
        "i hope you are well",
        "thank you",
        "thanks again",
        "thanks",
        "hello",
        "hey",
        "hi",
        "dear",
    ] {
        if let Some(rest) = text.strip_prefix(greeting) {
            if rest.is_empty() || rest.starts_with([',', ':', '!', '.']) {
                return rest.trim_start_matches([',', ':', '!', '.', ' ']);
            }
            if directed_request(rest.trim_start()) {
                return rest.trim_start();
            }
        }
    }
    text
}

fn has_named_addressee(text: &str) -> bool {
    let named = without_greeting(text);
    let candidate = named.split_once([',', ':', '!']).map_or_else(
        || if named != text { named.trim() } else { "" },
        |(name, _)| name.trim(),
    );
    !candidate.is_empty()
        && candidate.split_whitespace().count() <= 3
        && candidate
            .chars()
            .all(|c| c.is_alphabetic() || c.is_whitespace() || matches!(c, '@' | '.' | '-' | '\''))
        && !directed_request(candidate)
}

pub(super) fn needs_reply(
    message: &mxr_store::DeskMessage,
    is_self: &dyn Fn(&str) -> bool,
) -> bool {
    directed_to_owner(&message.to, &message.evidence, is_self)
}

pub(super) fn directed_to_owner(
    to: &[mxr_core::Address],
    evidence: &mxr_core::mail_evidence::MailEvidence,
    is_self: &dyn Fn(&str) -> bool,
) -> bool {
    let owned: Vec<_> = to.iter().filter(|a| is_self(&a.email)).collect();
    if owned.is_empty() || evidence.headers.auto_generated || evidence.headers.list_id.is_some() {
        return false;
    }
    if evidence.written_text().is_none() {
        return false;
    }
    let mail = mail_text(evidence);
    let lower = mail.authored();
    let names: Vec<_> = owned
        .iter()
        .flat_map(|address| {
            let local = address.email.split('@').next().unwrap_or_default();
            let name = address.name.as_deref().unwrap_or(local);
            [name, name.split_whitespace().next().unwrap_or(name), local]
        })
        .filter(|name| name.len() >= 2)
        .map(str::to_lowercase)
        .collect();
    let names_owner = |line: &str| {
        names.iter().any(|name| {
            let line = without_greeting(line);
            line.strip_prefix(name.as_str()).is_some_and(|rest| {
                rest.trim().is_empty()
                    || rest.starts_with([',', ':', '!'])
                    || directed_request(rest.trim_start())
            })
        })
    };
    let opening = lower
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim();
    let opening = without_bare_greeting(opening);
    let owner_greeting = names_owner(opening);
    let other_greeting = !owner_greeting && has_named_addressee(opening);
    lower.lines().any(|line| {
        let line = without_bare_greeting(line.trim().trim_start_matches([',', ' ']));
        let request =
            (owner_greeting || (to.len() == 1 && !other_greeting)) && directed_request(line);
        let named_request = names.iter().any(|name| {
            let line = without_greeting(line);
            line.strip_prefix(name.as_str())
                .is_some_and(|tail| directed_request(tail.trim_start_matches([',', ':', ' '])))
        });
        (request || named_request)
            && ![
                "no need to",
                "don't ",
                "do not ",
                "not asking",
                "you don't need",
                "you not ",
            ]
            .iter()
            .any(|negation| line.contains(negation))
    })
}

fn relationship(signals: &KindSignals<'_>) -> mail_judge::Relationship {
    mail_judge::Relationship {
        wrote_to_sender: signals.sender.wrote_to || signals.written_to,
        answers_you: signals.evidence.thread_correspondence,
        same_organisation: signals.evidence.same_domain,
        asks_you: signals.reply_request,
        addressed_to_you: Some(signals.addressed || signals.copied),
        repeats_subjects: signals.sender.templated,
    }
}

fn judged_email<'a>(
    signals: &KindSignals<'a>,
    headers: &'a mail_judge::Headers,
    text: &'a mail_judge::Text,
    files: &'a [&'a str],
) -> mail_judge::Email<'a> {
    mail_judge::Email {
        from_name: signals.from_name,
        from_address: signals.email,
        subject: signals.subject,
        recipients: signals.recipients,
        headers,
        text,
        files,
    }
}

fn files<'a>(signals: &KindSignals<'a>) -> Vec<&'a str> {
    signals.evidence.files.iter().map(String::as_str).collect()
}

fn headers<'a>(signals: &KindSignals<'a>) -> Cow<'a, mail_judge::Headers> {
    let read = &signals.evidence.headers;
    let list_only_in_store = signals.has_list_id && read.list_id.is_none();
    if !list_only_in_store && signals.has_unsubscribe == read.unsubscribe {
        return Cow::Borrowed(read);
    }
    Cow::Owned(mail_judge::Headers {
        list_id: read
            .list_id
            .clone()
            .or_else(|| signals.has_list_id.then(String::new)),
        unsubscribe: read.unsubscribe || signals.has_unsubscribe,
        ..read.clone()
    })
}

pub(super) fn profile(signals: &KindSignals<'_>) -> mail_judge::Profile {
    mail_judge::profile(
        &judged_email(
            signals,
            &headers(signals),
            &mail_text(signals.evidence),
            &files(signals),
        ),
        &relationship(signals),
    )
}

#[cfg(test)]
pub(super) fn with_judged<T>(
    signals: &KindSignals<'_>,
    read: impl FnOnce(&mail_judge::Email<'_>, &mail_judge::Relationship) -> T,
) -> T {
    read(
        &judged_email(
            signals,
            &headers(signals),
            &mail_text(signals.evidence),
            &files(signals),
        ),
        &relationship(signals),
    )
}

const fn kind_of(pile: Pile) -> Option<SenderKind> {
    match pile {
        Pile::Messages => Some(SenderKind::Person),
        Pile::Notices => Some(SenderKind::Automated),
        Pile::Newsletters => Some(SenderKind::List),
        Pile::Todos | Pile::Records => None,
    }
}

fn ground(reason: Option<Reason>) -> (KindRuleData, &'static str) {
    let Some(reason) = reason else {
        return (KindRuleData::Person, "");
    };
    let rule = match reason {
        Reason::Sign(sign) => match sign {
            Sign::PersonalClient
            | Sign::FreeMail
            | Sign::AnswersOwner
            | Sign::WrittenReply
            | Sign::SameOrganisation
            | Sign::AsksOwner
            | Sign::NamedAddress
            | Sign::Signed
            | Sign::Forwarded
            | Sign::Brief
            | Sign::PersonName => KindRuleData::Person,
            Sign::WrittenTo | Sign::WroteToOrganisation => KindRuleData::WrittenTo,
            Sign::NameAtOrganisation | Sign::OrganisationName | Sign::RoleAddress => {
                KindRuleData::RoleAddress
            }
            Sign::MintedAddress | Sign::NotifyingAddress => KindRuleData::AutomatedAddress,
            Sign::NotAddressed | Sign::ListTag => KindRuleData::ListSender,
            Sign::Service
            | Sign::Campaign
            | Sign::Transactional
            | Sign::Notifier
            | Sign::Automatic
            | Sign::AutoReply
            | Sign::Bulk
            | Sign::BillingDocument
            | Sign::Informational => KindRuleData::BulkSender,
            Sign::NoReply => KindRuleData::NoReplyAddress,
            Sign::NotifyingDomain => KindRuleData::AutomatedDomain,
            Sign::NewsletterAddress => KindRuleData::NewsletterAddress,
            Sign::NewsletterDomain => KindRuleData::NewsletterDomain,
            Sign::Templated => KindRuleData::TemplatedSender,
            Sign::ListPost | Sign::ListId => KindRuleData::ListId,
            Sign::Unsubscribe | Sign::OneClick | Sign::HtmlUnsubscribe => {
                KindRuleData::ListUnsubscribe
            }
            Sign::BankAlert => KindRuleData::TransactionAlert,
            Sign::HeaderConflict | Sign::HtmlTemplate => KindRuleData::BulkSender,
            _ => KindRuleData::Content,
        },
        Reason::Wording(Cue::Question | Cue::Familiar | Cue::FirstPerson) => KindRuleData::Person,
        Reason::Learned => KindRuleData::Moved,
        _ => KindRuleData::Content,
    };
    let worded_below = matches!(
        reason,
        Reason::Sign(
            Sign::MintedAddress
                | Sign::NoReply
                | Sign::NotifyingAddress
                | Sign::NotifyingDomain
                | Sign::NewsletterAddress
                | Sign::NewsletterDomain
                | Sign::RoleAddress
                | Sign::Templated
                | Sign::ListPost
                | Sign::ListId
                | Sign::Unsubscribe
                | Sign::OneClick
                | Sign::BankAlert
                | Sign::BillingDocument
                | Sign::Informational
        )
    );
    (rule, if worded_below { "" } else { reason.text() })
}

pub(super) fn classify(signals: &KindSignals<'_>) -> Classification {
    if let Some(assessment) = signals.assessment {
        return stored_classification(assessment);
    }
    match signals.decision {
        Some(ScreenerDisposition::Deny) => {
            return Classification::settled(SenderKind::Denied, KindRuleData::Decision);
        }
        _ if signals.moved.is_some() => {}
        Some(ScreenerDisposition::Feed) => {
            return Classification::settled(SenderKind::List, KindRuleData::Decision);
        }
        Some(ScreenerDisposition::PaperTrail) => {
            return Classification::settled(SenderKind::Automated, KindRuleData::Decision);
        }
        Some(ScreenerDisposition::Allow) => {
            return Classification::settled(SenderKind::Person, KindRuleData::Decision);
        }
        Some(ScreenerDisposition::Unknown) | None => {}
    }
    if let Some(kind) = signals.moved {
        return Classification::settled(kind, KindRuleData::Moved);
    }
    if let Some((kind, _)) = signals.treatment {
        return Classification::settled(kind, KindRuleData::CustomRule);
    }
    if signals.is_delivery {
        return Classification::settled(SenderKind::Automated, KindRuleData::Delivery);
    }
    if signals.is_invite {
        return Classification::settled(SenderKind::Automated, KindRuleData::Invite);
    }
    let email_headers = headers(signals);
    let email_text = mail_text(signals.evidence);
    let email_files = files(signals);
    let email = judged_email(signals, &email_headers, &email_text, &email_files);
    let you = relationship(signals);
    let verdict = mail_judge::judge_with_corrections(&email, &you, signals.corrections);
    if !verdict.main.sure && verdict.main.reason != Some(Reason::Learned) {
        if let Some(refined) = super::neural_mode::refine(&email, &you) {
            return Classification {
                kind: kind_of(refined.pile).unwrap_or(SenderKind::Automated),
                rule: KindRuleData::Content,
                because: "",
                sure: refined.sure,
                also: refined
                    .second
                    .and_then(kind_of)
                    .map(|kind| (kind, KindRuleData::Content, "")),
            };
        }
    }
    let (rule, because) = ground(verdict.main.reason);
    Classification {
        kind: kind_of(verdict.main.pile).unwrap_or(SenderKind::Automated),
        rule,
        because,
        sure: verdict.main.sure,
        also: verdict.others.iter().find_map(|second| {
            let (rule, because) = ground(second.reason);
            Some((kind_of(second.pile)?, rule, because))
        }),
    }
}

pub(super) fn stored_classification(
    assessment: &mxr_core::assessment::MailAssessment,
) -> Classification {
    Classification {
        kind: kind_for_stored_mode(&assessment.home).unwrap_or(SenderKind::Denied),
        rule: stored_rule(&assessment.deciding.rule),
        because: "",
        sure: !assessment.fallback,
        also: None,
    }
}

fn reason(signals: &KindSignals<'_>, classification: Classification) -> String {
    let list_headers = if signals.has_unsubscribe {
        ", has List-Unsubscribe"
    } else if signals.has_list_id {
        ", sent to a mailing list"
    } else {
        ""
    };
    match classification.rule {
        KindRuleData::Fallback => mxr_core::assessment::UNSURE.into(),
        KindRuleData::Decision => match classification.kind {
            SenderKind::Person => "you marked this sender as a person",
            SenderKind::List => "you moved this sender to Newsletters",
            SenderKind::Automated => "you moved this sender to Notices",
            SenderKind::Denied => "you screened this sender out",
        }
        .to_string(),
        KindRuleData::Delivery => "delivery update".to_string(),
        KindRuleData::Invite => "calendar invite".to_string(),
        KindRuleData::AutomatedAddress => format!("automated sender{list_headers}"),
        KindRuleData::AutomatedDomain => format!("automated sending domain{list_headers}"),
        KindRuleData::NewsletterAddress => format!("newsletter address{list_headers}"),
        KindRuleData::NewsletterDomain => format!("newsletter sending domain{list_headers}"),
        KindRuleData::NoReplyAddress if signals.has_unsubscribe || signals.evidence.headers.unsubscribe => {
            "no-reply sender, has List-Unsubscribe".to_string()
        }
        KindRuleData::NoReplyAddress => "no-reply sender, no list headers".to_string(),
        KindRuleData::TransactionAlert => "bank or card transaction alert".to_string(),
        _ if !classification.because.is_empty() => classification.because.to_string(),
        KindRuleData::RoleAddress if signals.written_to || signals.sender.wrote_to => "a role address".to_string(),
        KindRuleData::RoleAddress => "a role address you have never written to".to_string(),
        KindRuleData::BulkSender if signals.evidence.headers.auto_generated => "message declares itself automatically generated".to_string(),
        KindRuleData::BulkSender => match purpose_evidence(signals).purpose {
            MessagePurpose::BillingDocument => "structured billing document: document reference, date, order or amount, and delivery framing".to_string(),
            MessagePurpose::Informational => "informational update: FYI or report delivery, recipient context, and no directed request".to_string(),
            _ => "automatic message-purpose evidence".to_string(),
        },
        KindRuleData::TemplatedSender => {
            "repeated subject templates with bulk precedence, and no correspondence history"
                .to_string()
        }
        KindRuleData::ListId if signals.has_unsubscribe => {
            "mailing list, has List-Unsubscribe".to_string()
        }
        KindRuleData::ListId => "mailing list".to_string(),
        KindRuleData::ListUnsubscribe => "has List-Unsubscribe".to_string(),
        KindRuleData::ListSender => "sends to mailing lists".to_string(),
        KindRuleData::Person if purpose_evidence(signals).human_reply && signals.reply_request => "authored reply with a request directed to an owned recipient".to_string(),
        KindRuleData::Person if purpose_evidence(signals).human_reply => "authored reply in existing correspondence; no new directed request detected".to_string(),
        KindRuleData::Person if signals.reply_request => "authored request directed to an owned recipient".to_string(),
        KindRuleData::Person => {
            "possible personal mail; no decisive list or automation evidence".to_string()
        }
        KindRuleData::Copied => COPIED_REASON.to_string(),
        KindRuleData::Content => "what the email says".to_string(),
        KindRuleData::WrittenTo => WRITTEN_TO_REASON.to_string(),
        KindRuleData::Moved => "you moved this email".to_string(),
        KindRuleData::CustomRule => format!(
            "sorted by rule: {}",
            signals.treatment.map_or("", |(_, name)| name)
        ),
    }
}

pub(super) const fn rule_tag(rule: KindRuleData) -> &'static str {
    match rule {
        KindRuleData::Fallback => "not sure",
        KindRuleData::Decision => "chosen",
        KindRuleData::Delivery => "delivery",
        KindRuleData::Invite => "invite",
        KindRuleData::AutomatedAddress | KindRuleData::AutomatedDomain => "automated",
        KindRuleData::NewsletterAddress | KindRuleData::NewsletterDomain => "newsletter",
        KindRuleData::ListId | KindRuleData::ListUnsubscribe | KindRuleData::ListSender => "list",
        KindRuleData::NoReplyAddress => "no-reply",
        KindRuleData::TransactionAlert => "bank alert",
        KindRuleData::RoleAddress => "role address",
        KindRuleData::BulkSender => "message purpose",
        KindRuleData::TemplatedSender => "templated",
        KindRuleData::Content => "content",
        KindRuleData::Person => "possible personal",
        KindRuleData::Copied => "copied",
        KindRuleData::WrittenTo => "written to",
        KindRuleData::Moved => "moved",
        KindRuleData::CustomRule => "custom rule",
    }
}

pub(super) const WRITTEN_TO_REASON: &str = "addressed to you by someone you've written to";

pub(super) const COPIED_REASON: &str = "copied to you, or sent to a crowd, and not your turn";

pub(super) fn rule_name(rule: KindRuleData) -> String {
    serde_json::to_value(rule)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "person".into())
}

fn stored_rule(rule: &str) -> KindRuleData {
    serde_json::from_value(serde_json::Value::String(rule.to_string()))
        .unwrap_or(KindRuleData::Person)
}

fn home_data(home: &str) -> SenderKindData {
    match home {
        "reading" => SenderKindData::Reading,
        "updates" => SenderKindData::PaperTrail,
        "messages" => SenderKindData::People,
        _ => SenderKindData::ScreenedOut,
    }
}

pub(super) fn describe_assessment(
    assessment: &mxr_core::assessment::MailAssessment,
) -> mxr_protocol::MailKindData {
    mxr_protocol::MailKindData {
        kind: home_data(&assessment.home),
        rule: stored_rule(&assessment.deciding.rule),
        reason: assessment.deciding.reason.clone(),
        corrected: matches!(assessment.deciding.source.as_str(), "you" | "teaching_rule"),
    }
}

pub(super) fn sits_in(assessment: &mxr_core::assessment::MailAssessment, kind: SenderKind) -> bool {
    describe_homes(assessment).any(|home| home.kind == kind.to_data())
}

pub(super) fn describe_homes(
    assessment: &mxr_core::assessment::MailAssessment,
) -> impl Iterator<Item = mxr_protocol::MailKindData> + '_ {
    std::iter::once(describe_assessment(assessment)).chain(assessment.also.iter().map(|also| {
        mxr_protocol::MailKindData {
            kind: home_data(&also.home),
            rule: stored_rule(&also.rule),
            reason: also.reason.clone(),
            corrected: false,
        }
    }))
}

pub(super) fn describe(signals: &KindSignals<'_>) -> MailKindData {
    describe_classified(signals, classify(signals))
}

pub(super) fn describe_classified(
    signals: &KindSignals<'_>,
    classification: Classification,
) -> MailKindData {
    if let Some(assessment) = signals.assessment {
        return describe_assessment(assessment);
    }
    MailKindData {
        kind: classification.kind.to_data(),
        rule: classification.rule,
        reason: reason(signals, classification),
        corrected: matches!(
            classification.rule,
            KindRuleData::Decision | KindRuleData::Moved
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signals(email: &str) -> KindSignals<'_> {
        KindSignals {
            assessment: None,
            evidence: Lazy::force(&EMPTY_EVIDENCE),
            reply_request: false,
            recipients: 1,
            email,
            from_name: "",
            subject: "",
            sender: SenderFacts::default(),
            has_list_id: false,
            has_unsubscribe: false,
            is_delivery: false,
            is_invite: false,
            decision: None,
            written_to: false,
            addressed: true,
            copied: false,
            moved: None,
            treatment: None,
            corrections: &[],
        }
    }

    static EMPTY_EVIDENCE: Lazy<mxr_core::mail_evidence::MailEvidence> =
        Lazy::new(Default::default);

    #[test]
    fn messages_visibility_is_not_a_human_response() {
        let chosen = KindSignals {
            moved: Some(SenderKind::Person),
            ..signals("no-reply@studio.example")
        };
        assert_eq!(classify(&chosen).kind, SenderKind::Person);
        assert!(!human_response(&chosen));
        let acknowledgement = KindSignals {
            written_to: true,
            evidence: &mxr_core::mail_evidence::MailEvidence {
                text: Some("Thanks, received.".into()),
                ..Default::default()
            },
            ..signals("sam@studio.example")
        };
        assert!(human_response(&acknowledgement));
        assert!(!kept_in_messages(&KindSignals {
            moved: Some(SenderKind::List),
            decision: Some(ScreenerDisposition::Allow),
            ..signals("sam@studio.example")
        }));
    }

    #[test]
    fn positive_human_invoice_reply_beats_address_hints_not_message_automation() {
        let evidence = mxr_core::mail_evidence::MailEvidence {
            headers: mail_judge::Headers {
                is_reply: true,
                ..mail_judge::Headers::NONE
            },
            text: Some("Could you confirm the invoice reference?".into()),
            ..Default::default()
        };
        let reply = KindSignals {
            evidence: &evidence,
            reply_request: true,
            from_name: "Ana Ruiz",
            subject: "Re: Invoice INV-123 for USD 12.00",
            ..signals("billing@studio.example")
        };
        assert_eq!(classify(&reply).kind, SenderKind::Person);
        assert_ne!(
            classify(&KindSignals {
                has_list_id: true,
                ..reply
            })
            .kind,
            SenderKind::Person
        );
        let generated = mxr_core::mail_evidence::MailEvidence {
            headers: mail_judge::Headers {
                auto_generated: true,
                ..mail_judge::Headers::NONE
            },
            ..evidence.clone()
        };
        assert_eq!(
            classify(&KindSignals {
                evidence: &generated,
                ..reply
            })
            .kind,
            SenderKind::Automated
        );
    }

    #[test]
    fn a_reply_can_answer_without_requesting_another_reply() {
        let evidence = mxr_core::mail_evidence::MailEvidence {
            headers: mail_judge::Headers {
                is_reply: true,
                ..mail_judge::Headers::NONE
            },
            text: Some("I've corrected the account name. No action is required.".into()),
            ..Default::default()
        };
        let reply = KindSignals {
            evidence: &evidence,
            written_to: true,
            from_name: "Ana Ruiz",
            subject: "Re: Wrong name on our account",
            ..signals("billing@vendor.example")
        };
        assert_eq!(classify(&reply).kind, SenderKind::Person);
        assert!(human_response(&reply));
        let generated = mxr_core::mail_evidence::MailEvidence {
            headers: mail_judge::Headers {
                auto_generated: true,
                ..mail_judge::Headers::NONE
            },
            text: Some("The account name was updated. No action is required.".into()),
            ..evidence.clone()
        };
        let automatic = KindSignals {
            evidence: &generated,
            from_name: "Vendor Billing",
            ..reply
        };
        assert_eq!(classify(&automatic).kind, SenderKind::Automated);
        assert!(!human_response(&automatic));
    }

    #[test]
    fn headerless_document_purpose_needs_independent_fields_and_delivery_context() {
        let evidence = mxr_core::mail_evidence::MailEvidence { text: Some(
            "Invoice number: AB12345\nInvoice date: 2026-10-18\nOrder number: PO23456\nThank you for your purchase. Your billing document is attached.".into()), ..Default::default() };
        let document = KindSignals {
            evidence: &evidence,
            written_to: true,
            ..signals("alex@vendor.example")
        };
        assert_eq!(classify(&document).kind, SenderKind::Automated);
        assert!(describe(&document)
            .reason
            .contains("structured billing document"));
        assert_eq!(
            classify(&KindSignals {
                has_unsubscribe: true,
                ..document
            })
            .kind,
            SenderKind::Automated,
            "a delivery opt-out does not turn a structured billing document into a newsletter"
        );
        let paired_fields = mxr_core::mail_evidence::MailEvidence { text: Some("Document number\nXY7788\nBilling date\n18/10/2026\nAmount due\n12.00 USD\nYour billing document is available.".into()), ..Default::default() };
        assert_eq!(
            classify(&KindSignals {
                evidence: &paired_fields,
                ..document
            })
            .kind,
            SenderKind::Automated
        );
        let personal = mxr_core::mail_evidence::MailEvidence { headers: mail_judge::Headers { is_reply: true, ..mail_judge::Headers::NONE }, text: Some(
            "Hi User,\nI corrected the invoice. Could you check the new total before I send it to accounts?\nInvoice number: AB12345\nInvoice date: 2026-10-18\nOrder number: PO23456\nAmount due: USD 12.00\n\nThanks,\nAlex".into()), ..Default::default() };
        let discussion = KindSignals {
            evidence: &personal,
            reply_request: true,
            ..document
        };
        assert_eq!(classify(&discussion).kind, SenderKind::Person);
        assert!(human_response(&discussion));
        for (generated, list, email) in [
            (true, false, "alex@vendor.example"),
            (false, true, "alex@vendor.example"),
            (false, false, "no-reply@vendor.example"),
        ] {
            let evidence = mxr_core::mail_evidence::MailEvidence {
                headers: mail_judge::Headers {
                    auto_generated: generated,
                    ..mail_judge::Headers::NONE
                },
                text: Some("Hi User,\nCould you confirm the amended invoice?\nInvoice number: AB12345\nInvoice date: 2026-10-18\nOrder number: PO23456\nAmount due: USD 12.00\nThank you for your purchase. Your billing document is attached.".into()),
                ..Default::default()
            };
            let automatic = KindSignals {
                evidence: &evidence,
                has_list_id: list,
                email,
                ..discussion
            };
            assert_ne!(classify(&automatic).kind, SenderKind::Person);
            assert!(!human_response(&automatic));
        }
        let incomplete = mxr_core::mail_evidence::MailEvidence {
            text: Some("Invoice number: AB12345\nCan we discuss this invoice?".into()),
            ..Default::default()
        };
        assert_eq!(
            classify(&KindSignals {
                evidence: &incomplete,
                ..document
            })
            .kind,
            SenderKind::Person
        );
    }

    #[test]
    fn list_mail_is_reading_by_its_strongest_header() {
        let list = KindSignals {
            has_list_id: true,
            has_unsubscribe: true,
            ..signals("editor@weekly.example")
        };
        let described = describe(&list);
        assert_eq!(described.kind, SenderKindData::Reading);
        assert!(
            matches!(
                (described.rule, described.reason.as_str()),
                (KindRuleData::ListId, "mailing list, has List-Unsubscribe")
                    | (KindRuleData::ListUnsubscribe, "has List-Unsubscribe")
            ),
            "{described:?}"
        );

        let unsubscribe_only = describe(&KindSignals {
            has_unsubscribe: true,
            ..signals("editor@weekly.example")
        });
        assert_eq!(unsubscribe_only.rule, KindRuleData::ListUnsubscribe);
        assert_eq!(unsubscribe_only.reason, "has List-Unsubscribe");
    }

    #[test]
    fn the_users_choice_beats_every_automatic_rule() {
        let robot = KindSignals {
            has_list_id: true,
            is_delivery: true,
            ..signals("no-reply@shop.example.com")
        };
        for (disposition, kind, reason) in [
            (
                ScreenerDisposition::Allow,
                SenderKindData::People,
                "you marked this sender as a person",
            ),
            (
                ScreenerDisposition::Feed,
                SenderKindData::Reading,
                "you moved this sender to Newsletters",
            ),
            (
                ScreenerDisposition::PaperTrail,
                SenderKindData::PaperTrail,
                "you moved this sender to Notices",
            ),
            (
                ScreenerDisposition::Deny,
                SenderKindData::ScreenedOut,
                "you screened this sender out",
            ),
        ] {
            let described = describe(&KindSignals {
                decision: Some(disposition),
                ..robot
            });
            assert_eq!(described.kind, kind);
            assert_eq!(described.rule, KindRuleData::Decision);
            assert_eq!(described.reason, reason);
            assert!(described.corrected);
            assert_eq!(kind_for(disposition_for(kind)), Some(kind));
        }
        let unknown = describe(&KindSignals {
            decision: Some(ScreenerDisposition::Unknown),
            ..robot
        });
        assert_eq!(unknown.rule, KindRuleData::Delivery);
        assert_eq!(kind_for(ScreenerDisposition::Unknown), None);
    }

    #[test]
    fn bank_and_card_alerts_are_paper_trail() {
        for email in [
            "inContact@bank.example",
            "transactions@card.example",
            "statements@bank.example",
        ] {
            let described = describe(&signals(email));
            assert_eq!(described.kind, SenderKindData::PaperTrail, "{email}");
            assert_eq!(described.rule, KindRuleData::AutomatedAddress, "{email}");
        }
        for subject in [
            "Bank:-) R437.77 reserved for purchase @ Example Store from a/c..123456 using card..6131",
            "Card ending in 4321: USD 9.99",
        ] {
            let described = describe(&KindSignals {
                subject,
                ..signals("care@bank.example")
            });
            assert_eq!(described.kind, SenderKindData::PaperTrail, "{subject}");
            assert_eq!(described.rule, KindRuleData::TransactionAlert, "{subject}");
            assert_eq!(described.reason, "bank or card transaction alert");
        }
        for subject in [
            "Re: paid £40.00 for the tickets",
            "Dinner on Friday?",
            "Invoice 2026-114",
            "Can you send £40 for the tickets",
            "I paid £40.00 for the tickets",
            "Invoice 2026-114 for USD 12.00",
        ] {
            let described = describe(&KindSignals {
                subject,
                ..signals("maya@orbit.example")
            });
            assert_ne!(described.rule, KindRuleData::TransactionAlert, "{subject}");
        }
        for subject in ["Dinner on Friday?", "Can you send £40 for the tickets"] {
            let described = describe(&KindSignals {
                subject,
                ..signals("maya@orbit.example")
            });
            assert_eq!(described.kind, SenderKindData::People, "{subject}");
        }
    }

    fn contact(outbound: u32, subjects: &[&str], bulk_headers: bool) -> DeskContact {
        DeskContact {
            email: "x@example.com".into(),
            display_name: None,
            first_seen_at: chrono::Utc::now(),
            total_inbound: subjects.len() as u32,
            total_outbound: outbound,
            is_list_sender: false,
            cadence_seconds: None,
            history: mxr_store::SenderHistory {
                subjects: subjects.iter().map(ToString::to_string).collect(),
                bulk_headers,
            },
        }
    }

    #[test]
    fn a_sender_you_never_wrote_to_must_write_like_a_person() {
        let never = contact(0, &["Hello"], false);
        for email in [
            "forex@bank.example",
            "hello@toys.example",
            "team-uk@app.example",
            "support+uk@app.example",
        ] {
            let described = describe(&KindSignals {
                sender: SenderFacts::of(Some(&never)),
                ..signals(email)
            });
            assert_eq!(described.kind, SenderKindData::PaperTrail, "{email}");
            assert_eq!(described.rule, KindRuleData::RoleAddress, "{email}");
        }
        let bulk = contact(0, &["Your monthly statement"], true);
        let described = describe(&KindSignals {
            sender: SenderFacts::of(Some(&bulk)),
            ..signals("statements-desk@broker.example")
        });
        assert_eq!(described.rule, KindRuleData::AutomatedAddress);
        let described = describe(&KindSignals {
            sender: SenderFacts::of(Some(&bulk)),
            ..signals("dan@broker.example")
        });
        assert_eq!(described.kind, SenderKindData::People);
        assert_eq!(described.rule, KindRuleData::Person);
        let templated: Vec<String> = (0..40)
            .map(|n| {
                if n % 2 == 0 {
                    format!("Payment Confirmation {n}")
                } else {
                    format!("Re: Foreign Payment ref {}", 1000 + n)
                }
            })
            .collect();
        let templated: Vec<&str> = templated.iter().map(String::as_str).collect();
        let robot = contact(0, &templated, false);
        let described = describe(&KindSignals {
            sender: SenderFacts::of(Some(&robot)),
            evidence: &mxr_core::mail_evidence::MailEvidence {
                headers: mail_judge::Headers {
                    bulk: true,
                    ..mail_judge::Headers::NONE
                },
                ..Default::default()
            },
            ..signals("desk.officer@bank.example")
        });
        assert_eq!(described.kind, SenderKindData::PaperTrail);
        assert_eq!(described.rule, KindRuleData::TemplatedSender);
        assert_eq!(
            described.reason,
            "repeated subject templates with bulk precedence, and no correspondence history"
        );
    }

    #[test]
    fn someone_you_write_to_or_who_writes_like_a_person_stays_a_person() {
        let varied = contact(
            0,
            &[
                "Dinner on Friday?",
                "Photos from the trip",
                "Re: the flat",
                "Book recommendation",
                "Lunch next week",
                "Happy birthday!",
            ],
            false,
        );
        let described = describe(&KindSignals {
            sender: SenderFacts::of(Some(&varied)),
            ..signals("maya@orbit.example")
        });
        assert_eq!(described.kind, SenderKindData::People);
        let new = contact(0, &["Invoice 1", "Invoice 2"], false);
        assert_eq!(
            describe(&KindSignals {
                sender: SenderFacts::of(Some(&new)),
                ..signals("sam@studio.example")
            })
            .kind,
            SenderKindData::People
        );
        let answered = contact(2, &["Payment Confirmation"; 10], true);
        for email in ["support@app.example", "dan@broker.example"] {
            assert_eq!(
                describe(&KindSignals {
                    sender: SenderFacts::of(Some(&answered)),
                    ..signals(email)
                })
                .kind,
                SenderKindData::People,
                "{email}"
            );
        }
        let robot = contact(0, &["Payment Confirmation"; 10], true);
        let described = describe(&KindSignals {
            sender: SenderFacts::of(Some(&robot)),
            decision: Some(ScreenerDisposition::Allow),
            ..signals("forex@bank.example")
        });
        assert_eq!(described.kind, SenderKindData::People);
        assert!(described.corrected);
    }

    #[test]
    fn correspondence_history_does_not_erase_message_list_evidence() {
        for list in [
            KindSignals {
                has_list_id: true,
                has_unsubscribe: true,
                ..signals("maya@orbit.example")
            },
            KindSignals {
                has_unsubscribe: true,
                ..signals("no-reply@orbit.example")
            },
        ] {
            let known = describe(&KindSignals {
                written_to: true,
                ..list
            });
            assert_ne!(known.kind, SenderKindData::People);
            assert_ne!(known.rule, KindRuleData::WrittenTo);
            let copied_signals = KindSignals {
                written_to: true,
                addressed: false,
                ..list
            };
            assert_ne!(describe(&copied_signals).kind, SenderKindData::People);
            assert!(!kept_in_messages(&copied_signals));
            assert!(!kept_in_messages(&KindSignals {
                written_to: true,
                ..list
            }));
            assert_ne!(describe(&list).kind, SenderKindData::People);
        }
        let issue = mxr_core::mail_evidence::MailEvidence {
            text: Some("In this issue: three essays and a recipe.".into()),
            ..Default::default()
        };
        let newsletter = KindSignals {
            evidence: &issue,
            subject: "Issue 42: rye bread",
            ..signals("newsletter@orbit.example")
        };
        let by_address = describe(&KindSignals {
            written_to: true,
            ..newsletter
        });
        assert_eq!(by_address.kind, SenderKindData::Reading);
        assert_eq!(by_address.rule, KindRuleData::NewsletterAddress);
        assert_eq!(describe(&newsletter).kind, SenderKindData::Reading);
        let plain = describe(&KindSignals {
            written_to: true,
            ..signals("maya@orbit.example")
        });
        assert_eq!(plain.kind, SenderKindData::People);
        let decided = describe(&KindSignals {
            written_to: true,
            decision: Some(ScreenerDisposition::Feed),
            ..signals("maya@orbit.example")
        });
        assert_eq!(decided.kind, SenderKindData::Reading);
        let machine = describe(&KindSignals {
            written_to: true,
            ..signals("notifications@github.com")
        });
        assert_eq!(machine.kind, SenderKindData::PaperTrail);
    }

    #[test]
    fn a_move_of_one_email_beats_the_senders_decision_and_every_rule() {
        let moved = describe(&KindSignals {
            moved: Some(SenderKind::List),
            decision: Some(ScreenerDisposition::Allow),
            ..signals("maya@orbit.example")
        });
        assert_eq!(moved.kind, SenderKindData::Reading);
        assert_eq!(moved.rule, KindRuleData::Moved);
        assert_eq!(moved.reason, "you moved this email");
        assert!(moved.corrected);
        assert_eq!(
            kind_for_mode(ModeKindData::Updates),
            Some(SenderKind::Automated)
        );
        assert_eq!(kind_for_mode(ModeKindData::Todo), None);
        assert_eq!(kind_for_stored_mode("messages"), Some(SenderKind::Person));
        assert_eq!(kind_for_stored_mode("archive"), None);
    }

    #[test]
    fn authored_cache_evicts_when_idle() {
        let mut cache = AuthoredCache::default();
        let inserted_at = std::time::Instant::now();
        let text = Arc::new(mail_judge::Text::read(
            "Could you send the updated slides before Friday?",
            "Could you send the updated slides before Friday?",
        ));
        cache.insert(42, Arc::clone(&text), inserted_at);
        assert_eq!(cache.texts.len(), 1);
        assert!(cache.bytes > 0);

        cache.evict_if_idle(
            inserted_at + AUTHORED_CACHE_IDLE_TTL - std::time::Duration::from_secs(1),
        );
        assert_eq!(cache.texts.len(), 1);

        cache.evict_if_idle(inserted_at + AUTHORED_CACHE_IDLE_TTL);
        assert!(cache.texts.is_empty());
        assert_eq!(cache.bytes, 0);
    }
}
