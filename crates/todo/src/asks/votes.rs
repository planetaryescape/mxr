use super::{candidates::inside, AskInput};
use mxr_core::asks::*;
use once_cell::sync::Lazy;
use regex::Regex;

macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        static $name: Lazy<Regex> = Lazy::new(|| crate::bounded_regex($pattern));
    };
}
pattern!(
    NEEDS_ATTENTION,
    r"(?i)(?-u:\b)(?:requires?|needs?)\s+(?:some\s+|your\s+)?attention(?-u:\b)"
);
pattern!(
    REQUEST,
    r"(?i)(?-u:\b)(?:please|kindly|can you|could you|would you|will you|you must|need you to|you need to)(?-u:\b)"
);
pattern!(
    PROMISE,
    r"(?i)(?-u:\b)(?:i(?:'ll| will)|we(?:'ll| will)|i promise to|i can commit to)\s+(?:send|provide|upload|sign|pay|book|contact|return|prepare|complete|deliver|go through|update)(?-u:\b)"
);
pattern!(OFFER_SPEAKER, r"(?i)(?-u:\b)(?:i|we) (?:can|could)\s+");
pattern!(FUTURE_SPEAKER, r"(?i)(?-u:\b)(?:i|we)(?:'ll| will)\s+");
pattern!(
    CANCELLED,
    r"(?i)(?-u:\b)(?:do not|don't|no longer (?:need|require)|cancelled|canceled|not required|need not|no need to|not necessary)(?-u:\b)"
);
pattern!(
    CONDITIONAL,
    r"(?i)(?:^if(?-u:\b)|(?-u:\b)(?:might|maybe|perhaps|would have|could have|feel free to|(?:don't|do not) hesitate to|should you (?:have|need|wish|want|require)|in case (?:of|you|it|they|this|that))(?-u:\b)|(?-u:\b)let (?:me|us) know if you have (?:any )?questions(?-u:\b))"
);
pattern!(IF_WORD, r"(?i)(?-u:\b)(?:if|unless)(?-u:\b)");
pattern!(
    QUESTION_IF,
    r"(?i)(?-u:\b)(?:let (?:me|us) know|tell (?:me|us)|confirm|see|check|(?:do|would) you mind|even)\s+if(?-u:\b)"
);

pattern!(
    DONE,
    r"(?i)(?-u:\b)(?:i(?:'ve| have) (?:sent|paid|signed|uploaded|provided)|already (?:sent|paid|signed|done)|has been (?:signed|completed))(?-u:\b)"
);
pattern!(
    PLEASANTRY,
    r"(?i)^(?:hi(?-u:\b)|hello(?-u:\b)|dear(?-u:\b)|thanks?(?-u:\b)|thank you(?-u:\b)|how are you(?-u:\b)|hope you(?:'re| are) well(?-u:\b))"
);
pattern!(
    SIGN,
    r"(?i)(?-u:\b)(?:sign (?:the|your|this|our|my|a) (?:[a-z]+\s+){0,2}(?:form|contract|agreement|waiver|document|lease|nda)|signature (?:required|requested)|awaiting your signature|please sign(?-u:\b)|review and sign(?-u:\b)|(?:form|document|contract|agreement) must be signed)(?-u:\b)|^sign:\s*\S+"
);
pattern!(
    SIGN_REQUIREMENT,
    r"(?i)(?-u:\b)(?:signature (?:required|requested)|awaiting your signature|(?:form|document|contract|agreement) must be signed)(?-u:\b)|^(?:a|the|your) document to review and sign(?-u:\b)|(?-u:\b)sent you (?:a |the |your )?document(?: \S+){0,3} to review and sign(?-u:\b)"
);
pattern!(
    SIGN_PHRASAL_TAIL,
    r"(?i)^\s+(?:(?:out|up|off)(?-u:\b)|in(?:\s+(?:to|with|at|on|here|now|again)(?-u:\b)|[.,!?;:\s]*$)|on\s+to(?-u:\b))"
);
pattern!(
    SUPPORT_CONTACT,
    r"(?i)(?:^\s*contact\s+us(?:\s*(?:[:|(\[<]|at\b|for more\b|for details\b|$))|(?-u:\b)contact (?:me|us) (?:with|for|about|regarding) (?:any )?(?:questions|queries|more details|further details|help|support)(?-u:\b)|(?-u:\b)contact our (?:support|customer|help|sales|team|call centre|call center|adviser|advisor|friendly)(?-u:\b))"
);
pattern!(
    FORM_RECEIPT_SUBJECT,
    r"(?i)^(?:thanks for (?:filling out|submitting|completing)|copy of your response|your response to|form submission receipt)(?-u:\b)"
);
pattern!(
    SHIPPING_SUBJECT,
    r"(?i)(?-u:\b)(?:(?:dispatch|shipping|shipment|delivery|tracking)\s+(?:notification|update|confirmation|notice)|has shipped|out for delivery|on its way)(?-u:\b)"
);
pattern!(
    DELIVERY_SIGNATURE_ONLY,
    r"(?i)^\s*signature\s+required[.!:\s]*$"
);
pattern!(
    VERIFY,
    r"(?i)(?-u:\b)(?:verify|confirm|activate) (?:your |the |this )?(?:email(?: address)?|identity|account|phone number|registration)(?-u:\b)"
);
pattern!(
    SEND,
    r"(?i)(?-u:\b)send (?:me |us |you |the |your |a |an |my |our )"
);
pattern!(
    PROVIDE,
    r"(?i)(?-u:\b)(?:provide (?:me |us |the |your |a |an )|confirm your delivery address(?-u:\b))"
);
pattern!(UPLOAD, r"(?i)(?-u:\b)upload (?:the |your |a |an )");
pattern!(BOOK, r"(?i)(?-u:\b)book (?:the |your |a |an )");
pattern!(
    REVIEW,
    r"(?i)(?-u:\b)(?:(?:review|go through|update) (?:the |your |this |my |our |a )|take a look(?-u:\b))"
);
pattern!(
    PAY_PROMISE,
    r"(?i)(?-u:\b)pay (?:the |your |my |our |a |invoice(?-u:\b)|[£$€R])"
);
pattern!(
    QUESTION,
    r"(?i)^(?:what|when|where|who|which|how|does|do you|are you|is|would (?:this|that))(?-u:\b)"
);
pattern!(
    CONTACT,
    r"(?i)(?-u:\b)contact (?:the |your |our |me(?-u:\b)|us(?-u:\b))"
);
pattern!(
    REPLY,
    r"(?i)(?-u:\b)(?:reply|respond|let me know|let us know|what do you think|are you available|does (?:this|that) work|(?:can|could|would) you confirm|tell me (?:if|whether)|(?:share|send)(?: me| us)? your availability|would you have|shall we|are you (?:around|free))(?-u:\b)"
);

pattern!(
    RECIPIENT_ROLE,
    r"(?i)^(?:valued )?(?:customer|member|ratepayer|subscriber|resident|tenant|account holder|card ?holder|policy ?holder)$"
);
pattern!(
    REPLY_WITHDRAWAL,
    r"(?i)^(?:no need to|do not|don't|need not) (?:reply|respond|confirm)(?: to (?:me|us|this (?:email|message|question)))?[.!]?$"
);

pattern!(
    PURPOSE,
    r"(?i)\s+so (?:that )?(?:i|we) (?:can|will|know)(?-u:\b)"
);
pattern!(
    CHANGE,
    r"(?i)(?-u:\b)(?:make the change(?-u:\b)|check (?:the|your|this) |try )"
);
pattern!(
    PUBLIC_EVENT,
    r"(?i)(?-u:\b)(?:product webinar|marketing webinar|sales webinar|product demo|promotional event)(?-u:\b)"
);
pattern!(RSVP, r"(?i)(?-u:\b)rsvp(?-u:\b)");

fn has_word_tail_before(rest: &str, stop: &[char]) -> bool {
    let mut prev_is_word = false;
    let mut saw_char = false;
    for ch in rest.chars() {
        if stop.contains(&ch) {
            break;
        }
        saw_char = true;
        let is_word = ch.is_alphanumeric() || ch == '_';
        if prev_is_word != is_word {
            return true;
        }
        prev_is_word = is_word;
    }
    saw_char && prev_is_word
}

fn find_with_tail(text: &str, pattern: &Regex, stop: &[char]) -> Option<usize> {
    for found in pattern.find_iter(text) {
        if !found.as_str().ends_with(' ') || has_word_tail_before(&text[found.end()..], stop) {
            return Some(found.start());
        }
    }
    None
}

fn has_letter_after(text: &str, pattern: &Regex) -> bool {
    pattern.find_iter(text).any(|found| {
        text[found.end()..]
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
    })
}

fn find_sign(text: &str) -> Option<usize> {
    for found in SIGN.find_iter(text) {
        if found.as_str().to_ascii_lowercase().ends_with("sign")
            && SIGN_PHRASAL_TAIL.is_match(&text[found.end()..])
        {
            continue;
        }
        return Some(found.start());
    }
    None
}

fn is_wrapped_continuation(text: &str, prefix: &str) -> bool {
    let starts_lower = text
        .trim_start()
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_lowercase());
    let prefix_trimmed = prefix.trim_end_matches([' ', '\t']);
    if !starts_lower
        || prefix_trimmed.is_empty()
        || prefix_trimmed.ends_with("\n\n")
        || prefix_trimmed.ends_with("\r\n\r\n")
    {
        return false;
    }
    prefix_trimmed
        .trim_end()
        .chars()
        .next_back()
        .is_some_and(|ch| !matches!(ch, '.' | '?' | '!' | ':' | ';'))
}

fn preceding_sentence_clause(prefix: &str) -> &str {
    let paragraph = prefix
        .rsplit("\r\n\r\n")
        .next()
        .unwrap_or_default()
        .rsplit("\n\n")
        .next()
        .unwrap_or_default();
    paragraph.rsplit(['.', '?', '!']).next().unwrap_or_default()
}

fn action_speech(
    prefix: &str,
    speaker: Actor,
    recipient: Actor,
    promise: bool,
    explicit: bool,
    required: bool,
) -> Option<(Act, Actor, bool)> {
    match super::reply::statement(prefix, speaker, recipient) {
        Some((Act::Question, actor, declined)) if explicit || required => {
            Some((Act::Request, actor, declined))
        }
        Some(statement) => Some(statement),
        None if promise => Some((Act::Commitment, speaker, false)),
        None if explicit => Some((Act::Request, recipient, false)),
        None if required => Some((Act::Obligation, recipient, false)),
        None => None,
    }
}

pub(super) fn label(
    text: &str,
    prefix: &str,
    zone: usize,
    span: &AskSpan,
    facts: &AskFacts,
    doc: &DocumentReading,
    input: &AskInput<'_>,
) -> Vec<AskVote> {
    let amount = agreed_candidate(
        facts
            .amounts
            .iter()
            .enumerate()
            .filter(|(_, a)| inside(zone, span, a.zone, &a.span))
            .map(|(id, a)| (id, (a.minor, a.currency.as_str()))),
    );
    let due = agreed_candidate(
        facts
            .dates
            .iter()
            .enumerate()
            .filter(|(_, d)| inside(zone, span, d.zone, &d.span))
            .filter(|(_, d)| {
                doc.kind != DocumentKind::FailedPayment
                    || !facts.zones[d.zone].text[d.span.start..d.span.end]
                        .to_ascii_lowercase()
                        .starts_with("expires")
            })
            .map(|(id, d)| (id, d.at)),
    );
    let reference = agreed_candidate(
        facts
            .references
            .iter()
            .enumerate()
            .filter(|(_, r)| inside(zone, span, r.zone, &r.span))
            .map(|(id, r)| (id, (r.kind.as_str(), r.value.as_str()))),
    )
    .or_else(|| {
        facts
            .references
            .iter()
            .enumerate()
            .rev()
            .find(|(_, r)| {
                r.zone == zone
                    && r.span.end <= span.start
                    && !facts.zones[zone].text[r.span.end..span.start].contains("\n\n")
            })
            .map(|(id, _)| id)
    });
    let actor = actor(text, prefix, facts, input);
    let action_text = PURPOSE.find(text).map_or(text, |m| &text[..m.start()]);
    let base = AskTags {
        act: Act::Information,
        actor,
        state: AskState::Pending,
        action: ActionKind::Other,
        amount,
        due,
        reference,
    };
    let vote = |rule: &str, act, state, action, actor| AskVote {
        rule: rule.into(),
        tags: AskTags {
            act,
            actor,
            state,
            action,
            ..base.clone()
        },
    };
    if input.list_mail || input.bulk {
        return vec![vote(
            "genre",
            Act::Offer,
            AskState::Pending,
            ActionKind::Other,
            Actor::Nobody,
        )];
    }
    if facts.zones[zone].kind == ZoneKind::Subject
        && input.body.is_some()
        && !facts
            .zones
            .iter()
            .any(|z| z.kind == ZoneKind::Authored && !z.text.trim().is_empty())
    {
        return vec![vote(
            "context_only",
            Act::Information,
            AskState::Pending,
            ActionKind::Other,
            Actor::Nobody,
        )];
    }
    let automated = !facts.owner_authored && !input.reply_capable;
    if automated && FORM_RECEIPT_SUBJECT.is_match(input.subject) {
        return vec![vote(
            "form_receipt",
            Act::Information,
            AskState::Done,
            ActionKind::Other,
            Actor::Nobody,
        )];
    }
    let state = if CANCELLED.is_match(text) {
        AskState::Cancelled
    } else if DONE.is_match(text) {
        AskState::Done
    } else if !REQUEST.is_match(text) && inherited_offer(prefix) {
        AskState::Hypothetical
    } else if conditional_scope(text) || conditional_scope(preceding_sentence_clause(prefix)) {
        AskState::Conditional
    } else {
        AskState::Pending
    };
    let promise = PROMISE.is_match(text) || (!REQUEST.is_match(text) && inherited_promise(prefix));
    let promise_actor = if facts.owner_authored {
        Actor::Owner
    } else {
        Actor::Correspondent
    };
    let mut votes = Vec::new();
    if super::completion::required(text)
        && (REQUEST.is_match(text) || super::completion::includes_delivery(text))
    {
        votes.push(vote(
            "required_completion",
            Act::Obligation,
            state,
            ActionKind::Other,
            actor,
        ));
    }

    match doc.status {
        PaymentStatus::Complete | PaymentStatus::Credit | PaymentStatus::Automatic => {
            votes.push(vote(
                "document_state",
                Act::Information,
                AskState::Done,
                ActionKind::Pay,
                Actor::Nobody,
            ));
        }
        PaymentStatus::Due | PaymentStatus::PastDue | PaymentStatus::Failed
            if doc.required_fields_present =>
        {
            let action = if doc.status == PaymentStatus::Failed {
                ActionKind::FixPayment
            } else {
                ActionKind::Pay
            };
            let found = if action == ActionKind::FixPayment {
                find_with_tail(action_text, &REVIEW, &['?', '!', '.', '\n'])
            } else {
                PAY_PROMISE.find(action_text).map(|m| m.start())
            };
            let prefix = found.map_or("", |start| {
                action_text[..start]
                    .rsplit(['.', '?', '!', '\n', ';'])
                    .next()
                    .unwrap_or_default()
            });
            if let Some((act, action_actor, declined)) = action_speech(
                prefix,
                promise_actor,
                actor,
                promise,
                REQUEST.is_match(action_text),
                true,
            ) {
                votes.push(vote(
                    "document_required_fields",
                    act,
                    if declined { AskState::Cancelled } else { state },
                    action,
                    action_actor,
                ));
            }
        }
        _ if doc.kind == DocumentKind::Offer => {
            votes.push(vote(
                "offer",
                Act::Offer,
                state,
                ActionKind::Other,
                Actor::Nobody,
            ));
        }
        _ => {}
    }
    let lower = text.to_ascii_lowercase();
    let wrapped = is_wrapped_continuation(text, prefix);
    let imperative = !wrapped
        && [
            "send ",
            "provide ",
            "upload ",
            "book ",
            "contact ",
            "review ",
            "sign ",
            "sign:",
            "verify ",
            "confirm ",
            "activate ",
        ]
        .iter()
        .any(|verb| lower.starts_with(verb));
    let explicit = REQUEST.is_match(action_text) || promise || imperative;
    for (pattern, needs_tail, action, rule) in [
        (&*SIGN, false, ActionKind::Sign, "sign"),
        (&*VERIFY, false, ActionKind::Verify, "verify"),
        (&*SEND, true, ActionKind::Send, "send"),
        (&*PROVIDE, true, ActionKind::Provide, "provide"),
        (&*UPLOAD, true, ActionKind::Upload, "upload"),
        (&*BOOK, true, ActionKind::Book, "book"),
        (&*REVIEW, true, ActionKind::Other, "review"),
        (&*CONTACT, false, ActionKind::Contact, "contact"),
    ] {
        if automated
            && matches!(
                action,
                ActionKind::Contact | ActionKind::Book | ActionKind::Other
            )
        {
            continue;
        }
        if automated
            && action == ActionKind::Sign
            && DELIVERY_SIGNATURE_ONLY.is_match(action_text)
            && SHIPPING_SUBJECT.is_match(input.subject)
        {
            continue;
        }
        if action == ActionKind::Contact && SUPPORT_CONTACT.is_match(action_text) {
            continue;
        }
        let action_explicit = if automated
            && matches!(
                action,
                ActionKind::Send | ActionKind::Provide | ActionKind::Upload
            ) {
            REQUEST.is_match(action_text) || promise
        } else {
            explicit
        };
        let start = if action == ActionKind::Sign {
            find_sign(action_text)
        } else if needs_tail {
            find_with_tail(action_text, pattern, &['?', '!', '.', '\n'])
        } else {
            pattern.find(action_text).map(|m| m.start())
        };
        if let Some(start) = start {
            let Some((act, action_actor, declined)) = action_speech(
                &action_text[..start],
                promise_actor,
                actor,
                promise,
                action_explicit,
                action == ActionKind::Sign && SIGN_REQUIREMENT.is_match(action_text),
            ) else {
                continue;
            };
            if matches!(
                action,
                ActionKind::Send | ActionKind::Provide | ActionKind::Upload
            ) && super::completion::includes_delivery(text)
            {
                continue;
            }
            if action == ActionKind::Verify
                && (crate::detect::SECURITY.is_match(text)
                    || crate::detect::SECURITY.is_match(input.subject)
                    || crate::detect::SECURITY
                        .is_match(prefix.rsplit("\n\n").next().unwrap_or_default()))
            {
                votes.push(vote(
                    "security_notice",
                    Act::Information,
                    state,
                    action,
                    Actor::Nobody,
                ));
                continue;
            }
            if action == ActionKind::Other && doc.kind == DocumentKind::FailedPayment {
                continue;
            }
            if action == ActionKind::Send && doc.kind == DocumentKind::Bill
                || action == ActionKind::Other && REPLY.is_match(action_text)
            {
                continue;
            }
            votes.push(vote(
                rule,
                act,
                if declined { AskState::Cancelled } else { state },
                action,
                action_actor,
            ));
        }
    }
    if promise && PAY_PROMISE.is_match(text) {
        votes.push(vote(
            "promise_pay",
            Act::Commitment,
            state,
            ActionKind::Pay,
            if facts.owner_authored {
                Actor::Owner
            } else {
                Actor::Correspondent
            },
        ));
    }
    if votes.is_empty()
        && !automated
        && (REQUEST.is_match(action_text) || imperative)
        && find_with_tail(action_text, &CHANGE, &['?', '!', '.']).is_some()
        && !REPLY.is_match(action_text)
    {
        votes.push(vote(
            "change",
            Act::Request,
            state,
            ActionKind::Other,
            actor,
        ));
    }
    if votes.is_empty() && RSVP.is_match(action_text) {
        let public = !input.reply_capable
            || PUBLIC_EVENT.is_match(action_text)
            || PUBLIC_EVENT.is_match(prefix.rsplit("\n\n").next().unwrap_or_default());
        votes.push(vote(
            if public {
                "public_event_offer"
            } else {
                "authored_rsvp"
            },
            if public { Act::Offer } else { Act::Request },
            state,
            ActionKind::Reply,
            if public { Actor::Nobody } else { actor },
        ));
    }
    if votes.is_empty() && super::reply::feedback_invitation(text) {
        votes.push(vote(
            "optional_feedback",
            Act::Offer,
            state,
            ActionKind::Reply,
            Actor::Nobody,
        ));
    }
    if votes.is_empty()
        && (REPLY.is_match(text)
            || text.ends_with('?') && QUESTION.is_match(text) && !PLEASANTRY.is_match(text))
    {
        let speech = salutation(text).map_or(text, |(_, rest)| rest).trim_start();
        let statement = (!speech.ends_with('?') && !REQUEST.is_match(speech))
            .then(|| {
                let prefix = &speech[..REPLY.find(speech)?.start()];
                let (mut act, subject, declined) =
                    super::reply::statement(prefix, promise_actor, actor)?;
                if act == Act::Information && !declined {
                    if inherited_promise(prefix) {
                        act = Act::Commitment;
                    } else if inherited_offer(prefix) {
                        act = Act::Offer;
                    }
                }
                Some((act, subject, declined))
            })
            .flatten();
        let directed = speech.ends_with('?')
            || REQUEST.is_match(speech)
            || REPLY
                .find(speech)
                .is_some_and(|response| response.start() == 0)
            || withdraws_previous_reply(speech);
        let fallback = if directed {
            (Act::Question, actor, false)
        } else {
            (Act::Information, Actor::Nobody, false)
        };
        let (act, subject, declined) = statement.unwrap_or(fallback);
        votes.push(vote(
            "reply",
            act,
            if declined { AskState::Cancelled } else { state },
            ActionKind::Reply,
            subject,
        ));
    }
    if votes.is_empty() && (PLEASANTRY.is_match(text) || state != AskState::Pending) {
        votes.push(vote(
            "non_action",
            Act::Information,
            state,
            ActionKind::Other,
            Actor::Nobody,
        ));
    }
    votes
}

fn agreed_candidate<T: PartialEq>(
    mut candidates: impl Iterator<Item = (usize, T)>,
) -> Option<usize> {
    let (first, value) = candidates.next()?;
    candidates.all(|(_, other)| other == value).then_some(first)
}

fn inherited_offer(prefix: &str) -> bool {
    let preceding = prefix
        .rsplit(['.', '?', '!', '\n', ';'])
        .next()
        .unwrap_or_default();
    let lower = preceding.trim_end().to_ascii_lowercase();
    (lower.ends_with(" and") || lower.ends_with(" then"))
        && has_letter_after(preceding, &OFFER_SPEAKER)
}

fn inherited_promise(prefix: &str) -> bool {
    let preceding = prefix
        .rsplit(['.', '?', '!', '\n', ';'])
        .next()
        .unwrap_or_default();
    let lower = preceding.trim_end().to_ascii_lowercase();
    (lower.ends_with(" and") || lower.ends_with(" then"))
        && has_letter_after(preceding, &FUTURE_SPEAKER)
}

fn actor(text: &str, prefix: &str, facts: &AskFacts, input: &AskInput<'_>) -> Actor {
    if facts.owner_authored {
        return Actor::Correspondent;
    }
    let addressed = salutation(text).map(|(name, _)| name).or_else(|| {
        let mut paragraphs = prefix.rsplitn(2, "\n\n");
        let current = paragraphs.next().unwrap_or_default();
        salutation_header(current).or_else(|| {
            let previous = paragraphs.next()?.rsplit("\n\n").next()?;
            (previous
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count()
                == 1)
                .then(|| salutation_header(previous))
                .flatten()
        })
    });
    if let Some(name) = addressed {
        let matches_name = |own: &str| {
            own.eq_ignore_ascii_case(name)
                || own
                    .split_whitespace()
                    .next()
                    .is_some_and(|first| first.eq_ignore_ascii_case(name))
        };
        let known_other = std::iter::once(input.from)
            .chain(input.to)
            .chain(input.cc)
            .chain(input.bcc)
            .filter(|address| !(input.is_owner)(&address.email))
            .filter_map(|address| address.name.as_deref())
            .any(|other| {
                matches_name(other)
                    || name
                        .split_whitespace()
                        .next()
                        .is_some_and(|first| first.eq_ignore_ascii_case(other))
            });
        return if facts.owner_names.iter().any(|own| matches_name(own))
            || facts.owner_names.is_empty()
                && facts.recipient_role == RecipientRole::AloneTo
                && !known_other
        {
            Actor::Owner
        } else {
            Actor::ThirdParty
        };
    }
    let lower = text.to_lowercase();
    let own_name = facts
        .owner_names
        .iter()
        .any(|name| named_addressee(&lower, name));
    let other_name = input
        .to
        .iter()
        .filter(|a| !(input.is_owner)(&a.email))
        .filter_map(|a| a.name.as_ref())
        .any(|name| named_addressee(&lower, name));
    if other_name {
        return Actor::ThirdParty;
    }
    if own_name && facts.recipient_role != RecipientRole::List {
        return Actor::Owner;
    }
    match facts.recipient_role {
        RecipientRole::AloneTo => Actor::Owner,
        RecipientRole::SharedTo
            if own_name
                || facts
                    .owner_names
                    .iter()
                    .any(|name| named_addressee(&prefix.trim_start().to_lowercase(), name)) =>
        {
            Actor::Owner
        }
        RecipientRole::SharedTo => Actor::Everyone,
        RecipientRole::Cc | RecipientRole::Bcc | RecipientRole::Unknown | RecipientRole::List => {
            Actor::ThirdParty
        }
    }
}

/// Unsupported informational prose is not ask uncertainty. Keep only an
/// observed request/commitment or incomplete consequential document reading.
pub(super) fn eligible_uncertainty(text: &str, doc: &DocumentReading) -> bool {
    NEEDS_ATTENTION.is_match(text)
        || REQUEST.is_match(text)
        || PROMISE.is_match(text)
        || matches!(
            doc.kind,
            DocumentKind::Bill | DocumentKind::Statement | DocumentKind::FailedPayment
        )
        || find_sign(text).is_some()
        || VERIFY.is_match(text)
}

pub(super) fn withdraws_previous_reply(text: &str) -> bool {
    REPLY_WITHDRAWAL.is_match(text.trim())
}

fn salutation_header(part: &str) -> Option<&str> {
    part.lines()
        .filter(|line| !line.trim().is_empty())
        .find_map(|line| {
            salutation(line).and_then(|(name, rest)| rest.trim().is_empty().then_some(name))
        })
}

fn is_name_tail_char(ch: char) -> bool {
    ch.is_alphabetic() || matches!(ch, '\'' | '\u{2019}' | '-')
}

fn parse_salutation(trimmed: &str) -> Option<(bool, &str, char, &str)> {
    if trimmed.contains('\n') {
        return None;
    }
    let mut rest = trimmed;
    let mut has_greeting = false;
    for greeting in [
        "good afternoon",
        "good evening",
        "good morning",
        "howzit",
        "hello",
        "dear",
        "hey",
        "hi",
    ] {
        if rest
            .get(..greeting.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(greeting))
        {
            let after = &rest[greeting.len()..];
            let trimmed_after = after.trim_start_matches([' ', '\t']);
            if trimmed_after.len() < after.len() {
                rest = trimmed_after;
                has_greeting = true;
                break;
            }
        }
    }
    let name_start = trimmed.len() - rest.len();
    let mut pos = 0;
    for token in 0..3 {
        if token > 0 {
            let ws_len = rest[pos..]
                .bytes()
                .take_while(|b| *b == b' ' || *b == b'\t')
                .count();
            if ws_len == 0 {
                return None;
            }
            pos += ws_len;
        }
        let first = rest[pos..].chars().next()?;
        if !first.is_uppercase() {
            return None;
        }
        pos += first.len_utf8();
        let tail_start = pos;
        while let Some(ch) = rest[pos..].chars().next() {
            if !is_name_tail_char(ch) {
                break;
            }
            pos += ch.len_utf8();
        }
        if pos == tail_start {
            return None;
        }
        if let Some(sep @ (',' | ':')) = rest[pos..].chars().next() {
            let name = &trimmed[name_start..name_start + pos];
            let tail = &rest[pos + sep.len_utf8()..];
            return Some((has_greeting, name, sep, tail));
        }
    }
    None
}

fn salutation(text: &str) -> Option<(&str, &str)> {
    let (has_greeting, name, separator, rest) = parse_salutation(text.trim())?;
    if !has_greeting && separator == ':' || RECIPIENT_ROLE.is_match(name) {
        return None;
    }
    if matches!(
        name.to_ascii_lowercase().as_str(),
        "hi" | "hello"
            | "hey"
            | "dear"
            | "good morning"
            | "good afternoon"
            | "good evening"
            | "thanks"
            | "thank you"
            | "please"
            | "kindly"
            | "fyi"
            | "invoice"
            | "account"
            | "order"
            | "reference"
            | "policy"
            | "date"
            | "amount"
    ) {
        return None;
    }
    (rest.trim().is_empty() || REQUEST.is_match(rest) || REPLY.is_match(rest))
        .then_some((name, rest))
}

fn named_addressee(text: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    !name.is_empty()
        && (text.starts_with(&format!("{name},"))
            || name
                .split_whitespace()
                .next()
                .is_some_and(|first| text.starts_with(&format!("{first},"))))
}

fn conditional_scope(text: &str) -> bool {
    CONDITIONAL.is_match(text)
        || IF_WORD.find_iter(text).any(|condition| {
            !QUESTION_IF.find_iter(text).any(|question| {
                question.start() <= condition.start() && question.end() >= condition.end()
            })
        })
}
