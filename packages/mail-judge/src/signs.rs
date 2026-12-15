use crate::address::{address_hint, no_reply_address, role_address, AddressHint};
use crate::cues::{self, Cue, CueCounts};
use crate::notices::transaction_alert;
use crate::sender::{
    free_mail, minted_address, named_after_sender, sender_name, signed_by_sender, SenderName,
};
use crate::words::{self, WordScores};
use crate::{Email, Purpose, Relationship};

macro_rules! signs {
    ($($sign:ident => $because:literal;)*) => {
        /// A fact about an email that counts towards one kind or another.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Sign {
            $(#[doc = $because] $sign),*
        }

        impl Sign {
            pub(crate) const ALL: &[Self] = &[$(Self::$sign),*];

            pub(crate) const fn reason(self) -> &'static str {
                match self {
                    $(Self::$sign => $because),*
                }
            }
        }
    };
}

signs! {
    PersonalClient => "sent from a personal mail app";
    FreeMail => "sent from a personal address";
    WrittenTo => "from an address you have written to";
    WroteToOrganisation => "from an organisation you have written to";
    AnswersOwner => "a reply in a conversation you are part of";
    WrittenReply => "a written reply";
    SameOrganisation => "from your own organisation";
    AsksOwner => "asks you for something directly";
    NamedAddress => "from a person's own address";
    Signed => "signed by the sender";
    Forwarded => "forwarded by a person";
    Brief => "a short note";
    PersonName => "sent in a person's name";
    NameAtOrganisation => "sent for an organisation";
    OrganisationName => "sent in an organisation's name";
    MintedAddress => "from an address with a long number in it";
    NotAddressed => "not addressed to you";
    ListTag => "a tagged list post";
    Service => "sent through a bulk mail service";
    Campaign => "sent as a campaign";
    Transactional => "sent as a one-off notice";
    Notifier => "sent by a work tool";
    Automatic => "message declares itself automatically generated";
    AutoReply => "an automatic reply";
    NoReply => "from an address that takes no replies";
    NotifyingAddress => "from an address for notices";
    NotifyingDomain => "from a domain for notices";
    NewsletterAddress => "from a newsletter address";
    NewsletterDomain => "from a newsletter domain";
    RoleAddress => "from an address that a team owns";
    Templated => "the sender repeats the same subjects";
    ListPost => "sent to a mailing list";
    ListId => "sent to a mailing list";
    Unsubscribe => "offers an unsubscribe link";
    OneClick => "offers one-click unsubscribe";
    Bulk => "marked as bulk mail";
    BankAlert => "a bank or card transaction alert";
    BillingDocument => "a bill with a reference, a date and an amount";
    Informational => "sent for your information";
    LinkHeavy => "mostly links";
    FieldList => "a list of fields and values";
    SaysAutomatic => "says it was sent automatically";
    SaysSubscribed => "sent to subscribers";
    StatesTotal => "states an amount";
    DocumentFile => "has a document attached";
    NamedFile => "has a file attached that is named as a record";
    AsksInPerson => "a person asks you to act";
    HeaderConflict => "conflicting sender and mail client headers";
    HtmlTemplate => "formatted as an automated HTML email";
    HtmlUnsubscribe => "contains an unsubscribe link in the message";
}

pub(crate) const FIXED: usize = Sign::ALL.len();
pub(crate) const SIGN_COUNT: usize = FIXED + 2 * Cue::ALL.len();

/// Why an email was judged the way it was. `Display` gives a short phrase in
/// English, such as "an order or delivery notice".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reason {
    /// How the email was sent, and by whom.
    Sign(Sign),
    /// What the subject or the opening says.
    Wording(Cue),
    /// Matched a previous user correction on comparable mail from this sender.
    Learned,
}

impl Reason {
    pub(crate) fn at(index: usize) -> Self {
        Sign::ALL.get(index).map_or_else(
            || Self::Wording(Cue::ALL[(index - FIXED) % Cue::ALL.len()]),
            |sign| Self::Sign(*sign),
        )
    }

    /// The phrase that `Display` writes.
    pub const fn text(self) -> &'static str {
        match self {
            Self::Sign(sign) => sign.reason(),
            Self::Wording(cue) => cue.reason(),
            Self::Learned => "you moved similar mail from this sender",
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Signs {
    pub counts: [u8; SIGN_COUNT],
    pub words: WordScores,
    pub barred: Option<Sign>,
}

impl Signs {
    fn mark(&mut self, sign: Sign, seen: bool) {
        self.counts[sign as usize] = u8::from(seen);
    }
}

fn is_document(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ending)| {
        [
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "pages", "numbers",
            "csv", "rtf",
        ]
        .contains(&ending)
    })
}

fn list_tag(subject: &str) -> bool {
    let mut rest = subject.trim_start();
    for prefix in ["re:", "fw:", "fwd:", "aw:"] {
        rest = rest.strip_prefix(prefix).unwrap_or(rest).trim_start();
    }
    rest.strip_prefix('[')
        .and_then(|tagged| tagged.split_once(']'))
        .is_some_and(|(tag, _)| {
            (2..=24).contains(&tag.chars().count()) && tag.chars().any(char::is_alphabetic)
        })
}

pub(crate) fn observe(email: &Email<'_>, you: &Relationship) -> Signs {
    let headers = email.headers;
    let text = email.text;
    let hint = address_hint(email.from_address);
    let role = role_address(email.from_address);
    let no_reply = no_reply_address(email.from_address);
    let notifying = matches!(
        hint,
        Some(AddressHint::NotifyingName | AddressHint::NotifyingDomain)
    );
    let newsletter_hint = matches!(
        hint,
        Some(AddressHint::NewsletterName | AddressHint::NewsletterDomain)
    );
    let list = headers.list_id.is_some();
    let wrote_to = you.wrote_to_sender;
    let addressed = you.addressed_to_you.unwrap_or(true);
    let purpose = email.purpose(you);
    let subject_lower = email.subject.to_lowercase();
    let forwards = text.forwards
        || ["fw:", "fwd:", "wg:", "tr:", "rv:", "enc:", "i:"]
            .iter()
            .any(|prefix| subject_lower.trim_start().starts_with(prefix));
    let automatic = headers.auto_generated || headers.auto_replied;
    let service = headers.service.is_some() || headers.verp_return_path;
    let machine = automatic
        || headers.notifier.is_some()
        || no_reply
        || notifying
        || newsletter_hint
        || list
        || headers.unsubscribe;
    let written = !text.is_blank();
    let domain = email
        .from_address
        .split_once('@')
        .map_or("", |(_, domain)| domain);
    let refuted = headers.sender_refuted;
    let free_mail = free_mail(domain) && !role && !no_reply && !notifying && !newsletter_hint;
    let same_organisation = you.same_organisation && !free_mail && !refuted;
    let unaddressed = !addressed && !same_organisation;
    let outside_list = list && !same_organisation;
    let friend = free_mail && !refuted && (wrote_to || you.answers_you);
    let name = sender_name(email);
    let organisation = name == SenderName::Organisation || role;
    let signed = name != SenderName::Organisation && signed_by_sender(email, text.authored());
    let bank_alert = transaction_alert(email.subject);
    let html_automated =
        text.html_template || (text.html_hidden && (text.html_unsubscribe || text.links >= 3));
    let bulk_or_machine_header = service
        || headers.campaign
        || headers.bulk
        || automatic
        || headers.notifier.is_some()
        || no_reply
        || notifying
        || newsletter_hint;
    let client_conflict = headers.client_mismatch
        || (headers.personal_client
            && (bulk_or_machine_header
                || (headers.one_click_unsubscribe
                    && (organisation || !signed || text.html_unsubscribe))
                || text.html_unsubscribe));
    let reply_conflict = headers.is_reply
        && !you.answers_you
        && !wrote_to
        && (headers.campaign
            || headers.bulk
            || headers.auto_replied
            || newsletter_hint
            || outside_list
            || (headers.one_click_unsubscribe && (html_automated || text.html_unsubscribe)));
    let header_conflict = client_conflict || reply_conflict;
    let replies = headers.is_reply
        && !machine
        && !header_conflict
        && !text.html_unsubscribe
        && (you.answers_you
            || wrote_to
            || (written && !organisation && !service && !headers.campaign && !headers.bulk)
            || (!written && !organisation && free_mail));
    let subject = if forwards || (replies && you.answers_you) {
        CueCounts::default()
    } else {
        cues::count_subject(&subject_lower)
    };
    let hard_commercial = text.whole.has(Cue::AutomatedNotice)
        || text.whole.has(Cue::Offer)
        || text.whole.has(Cue::Basket)
        || text.whole.has(Cue::Issue)
        || text.whole.has(Cue::Code)
        || text.whole.has(Cue::Security)
        || text.whole.has(Cue::AwayReply)
        || text.whole.has(Cue::CalendarReply)
        || subject.has(Cue::Code)
        || subject.has(Cue::Security)
        || subject.has(Cue::Offer)
        || subject.has(Cue::Basket)
        || subject.has(Cue::Issue)
        || subject.has(Cue::AwayReply)
        || subject.has(Cue::CalendarReply)
        || text.billing
        || bank_alert;
    let non_personal_conflict = machine
        || service
        || headers.campaign
        || headers.bulk
        || hard_commercial
        || text.reports
        || text.total
        || text.html_unsubscribe
        || text.whole.has(Cue::Subscription)
        || subject.has(Cue::Subscription)
        || you.repeats_subjects;
    let silent_stranger = !written && !wrote_to && !headers.is_reply;
    let trusted_reply = you.answers_you && !refuted;
    let by_hand = !header_conflict
        && !hard_commercial
        && !text.reports
        && !text.total
        && !text.html_unsubscribe
        && text.opening.has(Cue::FirstPerson)
        && (text.opening.has(Cue::Question) || text.opening.has(Cue::Familiar) || signed);
    let carried = trusted_reply
        || (by_hand
            && (text.opening.has(Cue::Relayed)
                || signed
                || (!headers.unsubscribe
                    && !headers.campaign
                    && !headers.bulk
                    && !headers.one_click_unsubscribe)));
    let flagged_conflict =
        header_conflict && !same_organisation && !trusted_reply && non_personal_conflict;
    let barred = [
        (Sign::AutoReply, headers.auto_replied),
        (Sign::HeaderConflict, flagged_conflict),
        (Sign::Automatic, headers.auto_generated && !carried),
        (Sign::NoReply, no_reply && !carried),
        (Sign::Notifier, headers.notifier.is_some() && !carried),
        (Sign::ListId, outside_list && !friend),
        (
            Sign::Campaign,
            headers.campaign && !same_organisation && !trusted_reply,
        ),
        (
            Sign::NotifyingAddress,
            !carried && hint == Some(AddressHint::NotifyingName),
        ),
        (
            Sign::NotifyingDomain,
            !carried && hint == Some(AddressHint::NotifyingDomain),
        ),
        (
            Sign::NewsletterAddress,
            !trusted_reply && !same_organisation && hint == Some(AddressHint::NewsletterName),
        ),
        (
            Sign::NewsletterDomain,
            !trusted_reply && !same_organisation && hint == Some(AddressHint::NewsletterDomain),
        ),
        (
            Sign::Unsubscribe,
            headers.unsubscribe
                && !same_organisation
                && !trusted_reply
                && (flagged_conflict || hard_commercial || (!signed && !by_hand)),
        ),
        (Sign::RoleAddress, role && silent_stranger),
    ]
    .into_iter()
    .find_map(|(sign, holds)| holds.then_some(sign));
    let mut signs = Signs {
        counts: [0; SIGN_COUNT],
        words: if forwards {
            text.words
        } else {
            text.words.plus(words::in_subject(&subject_lower))
        },
        barred,
    };

    signs.mark(
        Sign::PersonalClient,
        headers.personal_client
            && !header_conflict
            && !text.html_unsubscribe
            && !(!wrote_to
                && !trusted_reply
                && !same_organisation
                && (text.reports
                    || you.repeats_subjects
                    || (role && text.whole.has(Cue::Subscription)))),
    );
    signs.mark(Sign::FreeMail, free_mail && !refuted);
    let known = wrote_to && !refuted;
    signs.mark(Sign::WrittenTo, known && !organisation);
    signs.mark(Sign::WroteToOrganisation, known && organisation);
    signs.mark(Sign::AnswersOwner, trusted_reply);
    signs.mark(Sign::WrittenReply, replies);
    signs.mark(Sign::SameOrganisation, same_organisation);
    signs.mark(Sign::AsksOwner, you.asks_you);
    signs.mark(
        Sign::NamedAddress,
        named_after_sender(email) && name != SenderName::Organisation && !refuted,
    );
    signs.mark(Sign::Signed, signed);
    signs.mark(
        Sign::Forwarded,
        forwards && !headers.unsubscribe && !no_reply && !flagged_conflict,
    );
    signs.mark(Sign::Brief, text.brief && !flagged_conflict);
    signs.mark(Sign::PersonName, name == SenderName::Person);
    signs.mark(
        Sign::NameAtOrganisation,
        name == SenderName::PersonAtOrganisation,
    );
    signs.mark(Sign::OrganisationName, name == SenderName::Organisation);
    signs.mark(
        Sign::MintedAddress,
        minted_address(email.from_address) && !free_mail,
    );
    signs.mark(Sign::NotAddressed, unaddressed);
    signs.mark(Sign::ListTag, unaddressed && list_tag(&subject_lower));
    signs.mark(Sign::Service, service);
    signs.mark(Sign::Campaign, headers.campaign);
    signs.mark(Sign::Transactional, headers.transactional_stream);
    signs.mark(Sign::Notifier, headers.notifier.is_some());
    signs.mark(Sign::Automatic, automatic);
    signs.mark(Sign::AutoReply, headers.auto_replied);
    signs.mark(Sign::NoReply, no_reply);
    signs.mark(
        Sign::NotifyingAddress,
        hint == Some(AddressHint::NotifyingName),
    );
    signs.mark(
        Sign::NotifyingDomain,
        hint == Some(AddressHint::NotifyingDomain),
    );
    signs.mark(
        Sign::NewsletterAddress,
        hint == Some(AddressHint::NewsletterName),
    );
    signs.mark(
        Sign::NewsletterDomain,
        hint == Some(AddressHint::NewsletterDomain),
    );
    signs.mark(Sign::RoleAddress, role);
    signs.mark(Sign::Templated, you.repeats_subjects && !wrote_to);
    signs.mark(Sign::ListPost, outside_list && headers.list_post);
    signs.mark(Sign::ListId, outside_list);
    signs.mark(Sign::Unsubscribe, headers.unsubscribe && !same_organisation);
    signs.mark(
        Sign::OneClick,
        headers.one_click_unsubscribe && !same_organisation,
    );
    signs.mark(Sign::Bulk, headers.bulk && !same_organisation);
    signs.mark(Sign::BankAlert, bank_alert);
    signs.mark(
        Sign::BillingDocument,
        purpose == Some(Purpose::BillingDocument),
    );
    signs.mark(Sign::Informational, purpose == Some(Purpose::Informational));
    signs.mark(Sign::LinkHeavy, text.links >= 3);
    let discussed = you.asks_you && replies;
    signs.mark(Sign::FieldList, text.reports && !discussed);
    signs.mark(Sign::SaysAutomatic, text.whole.has(Cue::AutomatedNotice));
    signs.mark(Sign::SaysSubscribed, text.whole.has(Cue::Subscription));
    signs.mark(Sign::StatesTotal, text.total);
    let names = || email.files.iter().map(|name| name.to_lowercase());
    signs.mark(Sign::DocumentFile, names().any(|name| is_document(&name)));
    signs.mark(
        Sign::NamedFile,
        names().any(|name| {
            let named = cues::count_subject(&name.replace(['_', '-', '.'], " "));
            named.has(Cue::Paper) || named.has(Cue::Money) || named.has(Cue::Booking)
        }),
    );
    let asks = [Cue::Question, Cue::Demand]
        .iter()
        .any(|cue| text.opening.has(*cue));
    signs.mark(
        Sign::AsksInPerson,
        asks && !machine && !flagged_conflict && (wrote_to || trusted_reply || signed),
    );
    signs.mark(Sign::HeaderConflict, flagged_conflict);
    signs.mark(Sign::HtmlTemplate, html_automated);
    signs.mark(Sign::HtmlUnsubscribe, text.html_unsubscribe);
    for (index, cue) in Cue::ALL.into_iter().enumerate() {
        signs.counts[FIXED + index] = subject.of(cue).min(2);
        signs.counts[FIXED + Cue::ALL.len() + index] = text.opening.of(cue).min(3);
    }
    signs
}
