#![cfg_attr(
    test,
    expect(clippy::unwrap_used, reason = "unit tests unwrap fixtures directly")
)]

pub mod extract;
pub mod ics_export;
pub mod schema_org;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub use ics_export::{render_event_ics, IcsExportInput};
pub use schema_org::{extract_schema_events, SchemaEvent};

#[derive(Debug, Clone, Copy, Default)]
pub struct Email<'a> {
    pub sender: &'a str,
    pub subject: &'a str,
    pub texts: &'a [&'a str],
    pub links: &'a [&'a str],
    pub html: Option<&'a str>,
    pub has_unsubscribe: bool,
    pub has_ics: bool,
    pub ics_method: Option<&'a str>,
    pub ics_status: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Meeting,
    Appointment,
    Reservation,
    TicketOrSocial,
    None,
}

impl EventKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Meeting => "meeting",
            Self::Appointment => "appointment",
            Self::Reservation => "reservation",
            Self::TicketOrSocial => "ticket_or_social",
            Self::None => "none",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "meeting" => Some(Self::Meeting),
            "appointment" => Some(Self::Appointment),
            "reservation" => Some(Self::Reservation),
            "ticket_or_social" => Some(Self::TicketOrSocial),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventStage {
    Proposed,
    Invited,
    Confirmed,
    Updated,
    Cancelled,
    Reminder,
    RsvpReply,
}

impl EventStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Invited => "invited",
            Self::Confirmed => "confirmed",
            Self::Updated => "updated",
            Self::Cancelled => "cancelled",
            Self::Reminder => "reminder",
            Self::RsvpReply => "rsvp_reply",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "proposed" => Some(Self::Proposed),
            "invited" => Some(Self::Invited),
            "confirmed" => Some(Self::Confirmed),
            "updated" => Some(Self::Updated),
            "cancelled" => Some(Self::Cancelled),
            "reminder" => Some(Self::Reminder),
            "rsvp_reply" => Some(Self::RsvpReply),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CalendarEvent {
    pub kind: EventKind,
    pub stage: EventStage,
    pub title: Option<String>,
    pub starts_at_text: Option<String>,
    pub ends_at_text: Option<String>,
    pub timezone_text: Option<String>,
    pub location_or_url: Option<String>,
    pub organizer: Option<String>,
    pub confirmation_ref: Option<String>,
    pub needs_rsvp: bool,
    pub odds: f32,
    pub uncertain: bool,
    pub signs: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Assessment {
    pub event: Option<CalendarEvent>,
    pub uncertain: bool,
    pub signs: Vec<&'static str>,
}

fn ac(patterns: &[&str]) -> AhoCorasick {
    AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .match_kind(MatchKind::LeftmostFirst)
        .build(patterns)
        .unwrap_or_else(|_| unreachable!())
}

static PROMO_SENDER_SUBDOMAIN: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "campaign.",
        "marketing.",
        "promo.",
        "promotions.",
        "newsletter.",
        "newsletters.",
        "digest.",
        "offers.",
        "deals.",
        "google-maps-noreply",
    ])
});

static NEGATIVE_PROMO: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "register now",
        "save your seat",
        "save your spot",
        "reserve your seat",
        "reserve your spot",
        "tickets on sale",
        "tickets now on sale",
        "get your tickets",
        "early bird",
        "early-bird",
        "last chance",
        "free webinar",
        "live webinar",
        "join our webinar",
        "watch the recording",
        "recording is now available",
        "sorry we missed you",
        "how was your",
        "rate your",
        "leave a review",
        "take our survey",
        "quick survey",
        "short survey",
        "% off",
        "flash sale",
        "promo code",
        "discount code",
        "don't miss out",
        "don't miss this",
        "events near you",
        "events you might like",
        "upcoming events this week",
        "what's on this week",
        "suggested meetups",
        "just scheduled:",
        "rsvps now open",
        "still spaces",
        "call for papers",
        "you're invited to try",
        "you are invited to try",
        "free demo",
        "book a demo",
        "newsletter",
        "weekly digest",
        "monthly digest",
        "in this issue",
        "interested in your products and services",
    ])
});

static NEGATIVE_NON_EVENT: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "out for delivery",
        "will be delivered",
        "order will be delivered",
        "parcel will be delivered",
        "has been shipped",
        "has shipped",
        "has been dispatched",
        "tracking number",
        "track your parcel",
        "track your package",
        "your parcel",
        "your package",
        "delivery attempt",
        "yourdelivery@",
        "verification code",
        "security code",
        "one-time passcode",
        "one-time code",
        "password reset",
        "reset your password",
        "new sign-in",
        "new login",
        "bank statement",
        "direct debit",
        "delivery status notification",
        "mail delivery subsystem",
        "address edit",
        "your edit to",
        "pull request",
        "merge request",
        "payment confirmation",
        "payment receipt",
        "invoice #",
        "upgrade offer",
        "bid for an upgrade",
        "renew your subscription",
        "subscription has expired",
        "your subscription",
        "mentioned you in",
        "you have added",
        "accessibility improvements",
        "zoom docs",
        "zoom canvas",
    ])
});

static SCHEDULING_SENDERS: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "calendly.com",
        "cal.com",
        "savvycal.com",
        "doodle.com",
        "tidycal.com",
        "acuityscheduling.com",
        "oncehub.com",
        "calendar-notification@google.com",
        "no-reply@zoom.us",
        "noreply@zoom.us",
        "zoom.us",
        "teams.microsoft.com",
        "whereby.com",
        "webex.com",
    ])
});

static SOCIAL_TICKET_SENDERS: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "lu.ma",
        "luma-mail.com",
        "luma.com",
        "partiful.com",
        "cineworld",
        "odeon.co.uk",
        "myvue.com",
        "ticketmaster",
        "dice.fm",
        "seetickets",
        "axs.com",
        "eventbrite",
        "meetup.com",
        "tiqets",
        "fatsoma",
        "skiddle",
        "residentadvisor",
        "ra.co",
        "feverup",
    ])
});

static RESERVATION_SENDERS: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "booking.com",
        "airbnb.com",
        "expedia",
        "hotels.com",
        "opentable",
        "resy.com",
        "sevenrooms",
        "thefork",
        "dishcult",
        "trainline",
        "eurostar",
        "britishairways",
        "easyjet",
        "ryanair",
        "lufthansa",
        "klm.com",
        "airfrance",
        "flytap",
        "virginatlantic",
        "emirates",
        "qatarairways",
        "delta.com",
        "united.com",
        "aa.com",
        "fastjet",
        "flyairlink",
        "rwandair",
        "hilton.com",
        "marriott",
        "ihg.com",
        "premierinn",
        "lner.co.uk",
        "gwr.com",
        "nationalrail",
        "avis.com",
        "hertz.com",
        "enterprise.com",
        "sixt.com",
    ])
});

static MEETING_CUES: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "invitation:",
        "updated invitation:",
        "canceled event:",
        "cancelled event:",
        "new time proposed:",
        "accepted this invitation",
        "declined this invitation",
        "tentatively accepted this invitation",
        "has accepted your invitation",
        "has declined your invitation",
        "google meet",
        "zoom meeting",
        "teams meeting",
        "video call",
        "intro call",
        "catch-up",
        "catch up",
        "standup",
        "sync with",
        "1:1",
        "one-on-one",
        "interview",
        "awaiting approval",
        "booking submitted",
        "pre-appointment call",
        "discovery call",
        "screening call",
    ])
});

static APPOINTMENT_CUES: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "your appointment",
        "appointment confirmed",
        "appointment confirmation",
        "appointment reminder",
        "appointment cancelled",
        "appointment canceled",
        "appointment rescheduled",
        "appointment booked",
        "appointment details",
        "new appointment:",
        "appointment",
        "dentist",
        "dental",
        "midwife",
        "mid-wife",
        "vaccination",
        "surgeon",
        "doctor",
        "gp appointment",
        "hospital appointment",
        "clinic appointment",
        "optician",
        "eye test",
        "vet appointment",
        "haircut",
        "barber",
        "salon appointment",
        "mot booking",
        "car service",
        "service booking",
        "planmyservice",
        "vehicle service",
        "mortgage appointment",
        "consultation",
        "parents' evening",
        "parents evening",
        "visa appointment",
        "biometrics appointment",
        "engineer visit",
        "service visit",
        "infant feeding class",
        "terminbestätigung",
        "terminerinnerung",
        "rendez-vous",
    ])
});

static RESERVATION_CUES: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "flight confirmation",
        "flight booking",
        "flight information",
        "flight departs",
        "for your flight",
        "your flight to",
        "check in to your",
        "check in online for your",
        "boarding pass",
        "your itinerary",
        "travel itinerary",
        "trip from ",
        "concursolutions",
        "check-in is open",
        "check in is open",
        "check-in instructions",
        "online check-in",
        "hotel confirmation",
        "hotel booking",
        "your stay at",
        "upcoming stay",
        "reservation confirmed",
        "reservation confirmation",
        "booking confirmed",
        "booking confirmation",
        "table reservation",
        "table for ",
        "your table at",
        "car hire",
        "car rental",
        "train ticket",
        "your journey",
        "departure time",
        "flight cancelled",
        "flight delayed",
        "buchungsbestätigung",
        "flugbestätigung",
        "confirmation de réservation",
    ])
});

static TICKET_SOCIAL_CUES: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "your tickets",
        "your ticket",
        "tickets for ",
        "tickets confirmed",
        "order confirmed for",
        "you're registered",
        "you are registered",
        "registration confirmed",
        "you're going",
        "you are going",
        "invited you to",
        "you're invited",
        "you are invited",
        "save the date",
        "grandparents day",
        "wedding invitation",
        "birthday party",
        "rsvp for",
        "event reminder",
        "doors open",
        "e-ticket",
        "eticket",
        "e-tickets",
        "mobile tickets",
    ])
});

static STAGE_CANCELLED: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "canceled event:",
        "cancelled event:",
        "has been cancelled",
        "has been canceled",
        "was cancelled",
        "was canceled",
        "booking cancelled",
        "booking canceled",
        "reservation cancelled",
        "reservation canceled",
        "appointment cancelled",
        "appointment canceled",
        "meeting cancelled",
        "meeting canceled",
        "event cancelled",
        "event canceled",
        "flight cancelled",
        "flight canceled",
        "cancelled:",
        "canceled:",
        "abgesagt",
        "annulé",
    ])
});

static STAGE_RSVP_REPLY: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "accepted:",
        "declined:",
        "tentative:",
        "tentatively accepted:",
        "has accepted",
        "has declined",
        "has tentatively accepted",
        "zugesagt:",
        "abgelehnt:",
        "accepté :",
        "refusé :",
    ])
});

static STAGE_UPDATED: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "updated invitation:",
        "updated invitation with note:",
        "rescheduled:",
        "has been rescheduled",
        "was rescheduled",
        "new time:",
        "time changed",
        "schedule change",
        "flight delayed",
        "gate change",
        "moved to ",
        "updated event",
    ])
});

static STAGE_REMINDER: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "reminder:",
        "appointment reminder",
        "event reminder",
        "meeting reminder",
        "starts in ",
        "starting soon",
        "starting in ",
        "starting tomorrow",
        "starts tomorrow",
        "see you tomorrow",
        "tomorrow at ",
        "check-in is open",
        "check in is open",
        "check-in is now open",
        "check-in instructions",
        "check in online",
        "check in to your",
        "almost time for your flight",
        "flight departs soon",
        "flight information",
        "online check-in is",
        "upcoming stay",
        "upcoming trip",
        "upcoming appointment",
        "don't forget your",
        "friendly reminder",
        "is coming up",
        "is tomorrow",
        "is today",
    ])
});

static STAGE_PROPOSED: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "awaiting approval",
        "booking submitted",
        "new time proposed:",
        "propose a new time",
        "are you free",
        "does that work",
        "does this work",
        "what times work",
        "let's schedule",
        "let us schedule",
        "when suits",
        "move our",
        "reschedule our",
        "can we move",
        "could we move",
        "availability for",
        "book a time",
        "pick a time",
    ])
});

static STAGE_INVITED: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "invitation:",
        "invited you to",
        "you're invited",
        "you are invited",
        "please rsvp",
        "kindly rsvp",
        "awaiting your response",
        "let us know if you can attend",
        "let me know if you can make it",
        "will you be attending",
        "save the date",
        "einladung:",
    ])
});

static STAGE_CONFIRMED: LazyLock<AhoCorasick> = LazyLock::new(|| {
    ac(&[
        "confirmed:",
        "is confirmed",
        "has been confirmed",
        "booking confirmed",
        "booking confirmation",
        "reservation confirmed",
        "reservation confirmation",
        "appointment confirmed",
        "appointment confirmation",
        "registration confirmed",
        "check-in complete",
        "check in complete",
        "you're registered",
        "you are registered",
        "you're going",
        "you are going",
        "your tickets",
        "boarding pass",
        "e-ticket",
        "itinerary",
        "has been booked",
        "is booked",
        "has been scheduled",
        "is scheduled",
    ])
});

pub fn find_event(email: &Email<'_>) -> Option<CalendarEvent> {
    assess_event(email).event
}

pub fn assess_event(email: &Email<'_>) -> Assessment {
    let mut signs: Vec<&'static str> = Vec::new();
    let subject = email.subject.trim();
    let sender = email.sender.trim();
    let body_joined = join_texts(email.texts);
    let combined = format!("{subject}\n{body_joined}");
    let subject_norm = subject.replace('\u{2019}', "'");
    let body_norm = body_joined.replace('\u{2019}', "'");
    let subject_and_open = format!("{subject_norm}\n{}", take_chars(&body_norm, 900));

    let has_promo = NEGATIVE_PROMO.is_match(&subject_and_open);
    let has_non_event = NEGATIVE_NON_EVENT.is_match(&subject_and_open);
    if has_promo {
        signs.push("promo_cue");
    }
    if has_non_event {
        signs.push("non_event_cue");
    }
    if email.has_unsubscribe {
        signs.push("has_unsubscribe");
    }

    if let Some(html) = email.html {
        let schema_events = extract_schema_events(html);
        if let Some(first) = schema_events.into_iter().next() {
            signs.push("schema_org");
            let mut stage = refine_stage_from_text(first.stage, subject, &subject_and_open);
            if let Some(method) = email.ics_method {
                match method.trim().to_ascii_uppercase().as_str() {
                    "CANCEL" => stage = EventStage::Cancelled,
                    "REPLY" => stage = EventStage::RsvpReply,
                    _ => {}
                }
            }
            let needs_rsvp = matches!(stage, EventStage::Invited | EventStage::Proposed);
            return Assessment {
                event: Some(CalendarEvent {
                    kind: first.kind,
                    stage,
                    title: first.title.or_else(|| extract::clean_title(subject)),
                    starts_at_text: first.starts_at_text,
                    ends_at_text: first.ends_at_text,
                    timezone_text: extract::extract_when_and_tz(subject, &body_joined).1,
                    location_or_url: first
                        .location
                        .or(first.url)
                        .or_else(|| extract::extract_location_or_url(email.links, &body_joined)),
                    organizer: first.organizer.or_else(|| sender_display(sender)),
                    confirmation_ref: first
                        .confirmation_ref
                        .or_else(|| extract::extract_confirmation_ref(&body_joined)),
                    needs_rsvp,
                    odds: 0.96,
                    uncertain: false,
                    signs: signs.clone(),
                }),
                uncertain: false,
                signs,
            };
        }
    }

    let is_promo_sender = PROMO_SENDER_SUBDOMAIN.is_match(sender);
    if is_promo_sender {
        signs.push("promo_sender");
    }
    let is_sched_sender = !is_promo_sender && SCHEDULING_SENDERS.is_match(sender);
    let is_social_sender = !is_promo_sender && SOCIAL_TICKET_SENDERS.is_match(sender);
    let is_res_sender = !is_promo_sender && RESERVATION_SENDERS.is_match(sender);
    if is_sched_sender {
        signs.push("sched_sender");
    }
    if is_social_sender {
        signs.push("social_sender");
    }
    if is_res_sender {
        signs.push("reservation_sender");
    }

    let rsvp_prefix = {
        let low = subject_norm.to_ascii_lowercase();
        (low.starts_with("accepted:")
            || low.starts_with("declined:")
            || low.starts_with("tentative:")
            || low.starts_with("tentatively accepted:"))
            && !is_promo_sender
            && !has_non_event
    };
    let meeting_hit = MEETING_CUES.is_match(&subject_and_open) || rsvp_prefix;
    let appointment_hit =
        APPOINTMENT_CUES.is_match(&subject_and_open) || APPOINTMENT_CUES.is_match(sender);
    let reservation_hit = RESERVATION_CUES.is_match(&subject_and_open);
    let ticket_hit = TICKET_SOCIAL_CUES.is_match(&subject_and_open);

    if meeting_hit {
        signs.push("meeting_cue");
    }
    if appointment_hit {
        signs.push("appointment_cue");
    }
    if reservation_hit {
        signs.push("reservation_cue");
    }
    if ticket_hit {
        signs.push("ticket_social_cue");
    }

    let has_video_link = extract::extract_location_or_url(email.links, &body_joined)
        .as_deref()
        .is_some_and(|v| v.starts_with("http"));
    if has_video_link {
        signs.push("video_link");
    }

    let spam_padded_invite = subject.contains("        ");
    if spam_padded_invite {
        signs.push("spam_padded_subject");
    }

    if email.has_ics {
        signs.push("has_ics");
        let bulk_promo_ics = spam_padded_invite
            || (has_non_event && !appointment_hit && !reservation_hit)
            || (email.has_unsubscribe
                && has_promo
                && !STAGE_CONFIRMED.is_match(&subject_and_open)
                && !is_sched_sender);
        if bulk_promo_ics {
            signs.push("bulk_promo_ics_blocked");
            return Assessment {
                event: None,
                uncertain: true,
                signs,
            };
        }

        let kind = if appointment_hit {
            EventKind::Appointment
        } else if reservation_hit || is_res_sender {
            EventKind::Reservation
        } else if (ticket_hit || is_social_sender) && !is_sched_sender {
            EventKind::TicketOrSocial
        } else {
            EventKind::Meeting
        };

        let base_stage = match (
            email.ics_method.map(str::to_ascii_uppercase).as_deref(),
            email.ics_status.map(str::to_ascii_uppercase).as_deref(),
        ) {
            (Some("CANCEL"), _) | (_, Some("CANCELLED")) => EventStage::Cancelled,
            (Some("REPLY"), _) => EventStage::RsvpReply,
            (Some("COUNTER"), _) => EventStage::Proposed,
            (Some("PUBLISH"), _) => EventStage::Confirmed,
            _ => {
                if STAGE_UPDATED.is_match(subject) {
                    EventStage::Updated
                } else if STAGE_CONFIRMED.is_match(subject) && is_sched_sender {
                    EventStage::Confirmed
                } else {
                    EventStage::Invited
                }
            }
        };
        let stage = refine_stage_from_text(base_stage, subject, &subject_and_open);
        let (starts_at_text, timezone_text) = extract::extract_when_and_tz(subject, &body_joined);
        return Assessment {
            event: Some(CalendarEvent {
                kind,
                stage,
                title: extract::clean_title(subject),
                starts_at_text,
                ends_at_text: None,
                timezone_text,
                location_or_url: extract::extract_location_or_url(email.links, &body_joined),
                organizer: sender_display(sender),
                confirmation_ref: extract::extract_confirmation_ref(&body_joined),
                needs_rsvp: stage == EventStage::Invited,
                odds: 0.95,
                uncertain: false,
                signs: signs.clone(),
            }),
            uncertain: false,
            signs,
        };
    }

    if spam_padded_invite {
        return Assessment {
            event: None,
            uncertain: false,
            signs,
        };
    }

    if is_promo_sender && !STAGE_CONFIRMED.is_match(&subject_and_open) {
        return Assessment {
            event: None,
            uncertain: false,
            signs,
        };
    }

    if has_non_event && !appointment_hit {
        return Assessment {
            event: None,
            uncertain: false,
            signs,
        };
    }

    let subject_low = subject_norm.to_ascii_lowercase();
    let calendar_invite_prefix = subject_low.starts_with("invitation:")
        || subject_low.starts_with("updated invitation:")
        || subject_low.starts_with("updated invitation with note:")
        || subject_low.starts_with("canceled event:")
        || subject_low.starts_with("cancelled event:")
        || subject_low.starts_with("new time proposed:")
        || subject_low.starts_with("new appointment:");

    let strong_confirmation = STAGE_CONFIRMED.is_match(&subject_and_open)
        || STAGE_CANCELLED.is_match(&subject_and_open)
        || STAGE_UPDATED.is_match(&subject_and_open)
        || STAGE_REMINDER.is_match(&subject_and_open)
        || rsvp_prefix
        || calendar_invite_prefix;

    if has_promo && !strong_confirmation && !appointment_hit {
        return Assessment {
            event: None,
            uncertain: false,
            signs,
        };
    }

    let mut score_meeting: f32 = 0.0;
    let mut score_appointment: f32 = 0.0;
    let mut score_reservation: f32 = 0.0;
    let mut score_ticket: f32 = 0.0;

    if is_sched_sender {
        score_meeting += 0.34;
    }
    if calendar_invite_prefix {
        score_meeting += 0.62;
    }
    if meeting_hit {
        score_meeting += 0.56;
    }
    if has_video_link {
        score_meeting += 0.28;
    }

    if appointment_hit {
        score_appointment += 0.74;
        if calendar_invite_prefix || rsvp_prefix {
            score_appointment += 0.20;
        }
    }

    if is_res_sender {
        score_reservation += 0.32;
    }
    if reservation_hit && !appointment_hit {
        score_reservation += 0.58;
    }

    if is_social_sender {
        score_ticket += 0.28;
    }
    if ticket_hit {
        score_ticket += 0.56;
    }

    if strong_confirmation {
        if score_meeting > 0.0 {
            score_meeting += 0.22;
        }
        if score_appointment > 0.0 {
            score_appointment += 0.22;
        }
        if score_reservation > 0.0 {
            score_reservation += 0.28;
        }
        if score_ticket > 0.0 {
            score_ticket += 0.28;
        }
    }

    if email.has_unsubscribe && !strong_confirmation {
        score_meeting -= 0.30;
        score_appointment -= 0.20;
        score_reservation -= 0.25;
        score_ticket -= 0.30;
    }
    if has_promo {
        score_meeting -= 0.40;
        score_appointment -= 0.30;
        score_reservation -= 0.35;
        score_ticket -= 0.45;
    }

    let best = [
        (EventKind::Meeting, score_meeting),
        (EventKind::Appointment, score_appointment),
        (EventKind::Reservation, score_reservation),
        (EventKind::TicketOrSocial, score_ticket),
    ]
    .into_iter()
    .max_by(|a, b| a.1.total_cmp(&b.1))
    .unwrap_or((EventKind::None, 0.0));

    let (best_kind, best_score) = best;
    let clamped = best_score.clamp(0.0, 0.99);

    if clamped < 0.55 {
        let uncertain = clamped >= 0.30
            || STAGE_PROPOSED.is_match(&subject_and_open)
            || STAGE_INVITED.is_match(&subject_and_open);
        return Assessment {
            event: None,
            uncertain,
            signs,
        };
    }

    let stage = infer_stage(subject, &subject_and_open, best_kind);
    let needs_rsvp = matches!(stage, EventStage::Invited)
        || (stage == EventStage::Proposed
            && subject_and_open
                .to_ascii_lowercase()
                .contains("awaiting approval"));
    let (starts_at_text, timezone_text) = extract::extract_when_and_tz(subject, &combined);
    let uncertain = clamped < 0.80;

    Assessment {
        event: Some(CalendarEvent {
            kind: best_kind,
            stage,
            title: extract::clean_title(subject),
            starts_at_text,
            ends_at_text: None,
            timezone_text,
            location_or_url: extract::extract_location_or_url(email.links, &combined),
            organizer: sender_display(sender),
            confirmation_ref: extract::extract_confirmation_ref(&combined),
            needs_rsvp,
            odds: clamped,
            uncertain,
            signs: signs.clone(),
        }),
        uncertain,
        signs,
    }
}

fn infer_stage(subject: &str, text: &str, kind: EventKind) -> EventStage {
    if STAGE_CANCELLED.is_match(subject) || STAGE_CANCELLED.is_match(text) {
        return EventStage::Cancelled;
    }
    if STAGE_RSVP_REPLY.is_match(subject) {
        return EventStage::RsvpReply;
    }
    if STAGE_UPDATED.is_match(subject) || STAGE_UPDATED.is_match(text) {
        return EventStage::Updated;
    }
    if STAGE_PROPOSED.is_match(subject) {
        return EventStage::Proposed;
    }
    if STAGE_REMINDER.is_match(subject) {
        return EventStage::Reminder;
    }
    if STAGE_CONFIRMED.is_match(subject) {
        return EventStage::Confirmed;
    }
    if STAGE_INVITED.is_match(subject) {
        return EventStage::Invited;
    }
    if STAGE_PROPOSED.is_match(text) {
        return EventStage::Proposed;
    }
    if STAGE_REMINDER.is_match(text) {
        return EventStage::Reminder;
    }
    if STAGE_CONFIRMED.is_match(text) {
        return EventStage::Confirmed;
    }
    if STAGE_INVITED.is_match(text) {
        return EventStage::Invited;
    }
    match kind {
        EventKind::Reservation | EventKind::Appointment | EventKind::TicketOrSocial => {
            EventStage::Confirmed
        }
        EventKind::Meeting | EventKind::None => EventStage::Invited,
    }
}

fn refine_stage_from_text(base: EventStage, subject: &str, text: &str) -> EventStage {
    if base == EventStage::Cancelled || base == EventStage::RsvpReply {
        return base;
    }
    if STAGE_CANCELLED.is_match(subject) {
        return EventStage::Cancelled;
    }
    if STAGE_UPDATED.is_match(subject) {
        return EventStage::Updated;
    }
    if STAGE_PROPOSED.is_match(subject) {
        return EventStage::Proposed;
    }
    if STAGE_REMINDER.is_match(subject) && base == EventStage::Confirmed {
        return EventStage::Reminder;
    }
    if STAGE_CANCELLED.is_match(text) && base != EventStage::Confirmed {
        return EventStage::Cancelled;
    }
    base
}

fn join_texts(texts: &[&str]) -> String {
    let mut out = String::new();
    for text in texts {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(take_chars(trimmed, 4000));
        if out.len() >= 6000 {
            break;
        }
    }
    out
}

fn take_chars(text: &str, limit: usize) -> &str {
    match text.char_indices().nth(limit) {
        Some((idx, _)) => &text[..idx],
        None => text,
    }
}

fn sender_display(sender: &str) -> Option<String> {
    let trimmed = sender.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name, _)) = trimmed.split_once('<') {
        let clean = name.trim().trim_matches('"');
        if !clean.is_empty() {
            return Some(clean.to_string());
        }
    }
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_calcom_awaiting_approval_as_proposed_meeting() {
        let ev = find_event(&Email {
            sender: "Cal.com <notifications@cal.com>",
            subject: "Awaiting approval: 30 Min Intro with Maya",
            texts: &["A new booking is awaiting approval for Thu, 21 May 2026 at 14:00 BST."],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(ev.kind, EventKind::Meeting);
        assert_eq!(ev.stage, EventStage::Proposed);
        assert!(ev.needs_rsvp);
    }

    #[test]
    fn suppresses_promotional_webinar_blasts() {
        let res = find_event(&Email {
            sender: "CloudCorp Marketing <events@cloudcorp.example>",
            subject: "Register now: Free live webinar on AI pipelines",
            texts: &["Save your seat today! Don't miss out on our live demo."],
            has_unsubscribe: true,
            ..Default::default()
        });
        assert!(res.is_none());
    }

    #[test]
    fn suppresses_parcel_delivery_emails() {
        let res = find_event(&Email {
            sender: "DPD <noreply@dpd.co.uk>",
            subject: "Your parcel is out for delivery today",
            texts: &["Track your parcel. Delivery window 10:00-11:00. Tracking number 12345678."],
            ..Default::default()
        });
        assert!(res.is_none());
    }

    #[test]
    fn classifies_dentist_appointment_reminder() {
        let ev = find_event(&Email {
            sender: "Clifton Dental <appointments@cliftondental.example>",
            subject: "Appointment reminder: Check-up tomorrow at 09:30",
            texts: &["This is a reminder for your dental appointment on 14 June 2026 at 09:30 BST.\nLocation: 12 High Street"],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(ev.kind, EventKind::Appointment);
        assert_eq!(ev.stage, EventStage::Reminder);
        assert_eq!(ev.location_or_url.as_deref(), Some("12 High Street"));
    }

    #[test]
    fn extracts_schema_org_flight_reservation() {
        let html = r#"<script type="application/ld+json">{"@type":"FlightReservation","reservationNumber":"K7QX2M","reservationStatus":"https://schema.org/ReservationConfirmed","reservationFor":{"@type":"Flight","flightNumber":"BA287","airline":{"name":"British Airways"},"departureAirport":{"iataCode":"LHR"},"arrivalAirport":{"iataCode":"LIS"},"departureTime":"2026-06-12T07:40:00+01:00"}}</script>"#;
        let ev = find_event(&Email {
            sender: "British Airways <noreply@ba.example>",
            subject: "Your flight confirmation",
            html: Some(html),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(ev.kind, EventKind::Reservation);
        assert_eq!(ev.stage, EventStage::Confirmed);
        assert_eq!(ev.confirmation_ref.as_deref(), Some("K7QX2M"));
        assert_eq!(ev.title.as_deref(), Some("LHR -> LIS BA287"));
    }

    #[test]
    fn renders_valid_folded_rfc5545_ics() {
        let start = chrono::DateTime::parse_from_rfc3339("2026-06-12T09:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let end = start + chrono::Duration::hours(1);
        let ics = render_event_ics(
            &IcsExportInput {
                uid: "evt-1@mxr.local",
                summary: "Dentist, check-up; Room A",
                starts_at: start,
                ends_at: end,
                all_day: false,
                location: Some("12 High Street"),
                description: Some("Bring card\nArrive early"),
                url: Some("https://clinic.example/booking/1"),
                organizer_email: Some("clinic@example.com"),
                organizer_name: Some("Clifton Dental"),
                status: Some("CONFIRMED"),
            },
            start,
        );
        assert!(ics.contains("BEGIN:VCALENDAR\r\n"));
        assert!(ics.contains("SUMMARY:Dentist\\, check-up\\; Room A\r\n"));
        assert!(ics.contains("DTSTART:20260612T090000Z\r\n"));
        assert!(ics.contains("END:VCALENDAR\r\n"));
    }

    #[test]
    fn suppresses_non_event_accepted_subscription_delivery_and_meetup_blasts() {
        assert!(find_event(&Email {
            sender: "Google Maps <google-maps-noreply@google.com>",
            subject: "Accepted: Your address edit to 12 High Street",
            texts: &["Thanks for improving Google Maps."],
            ..Default::default()
        })
        .is_none());

        assert!(find_event(&Email {
            sender: "Zoom <no-reply@zoom.us>",
            subject: "Renew your subscription in 10 days",
            texts: &["Your Zoom Pro plan renews soon."],
            ..Default::default()
        })
        .is_none());

        assert!(find_event(&Email {
            sender: "DPD <yourdelivery@dpd.co.uk>",
            subject: "Your furniture order will be delivered today between 11:48 - 12:48",
            texts: &["Your driver is on the way."],
            ..Default::default()
        })
        .is_none());

        assert!(find_event(&Email {
            sender: "Meetup <info@email.meetup.com>",
            subject: "Just scheduled: May Gophers Meetup",
            texts: &["RSVPs now open! Save your spot."],
            has_unsubscribe: true,
            ..Default::default()
        })
        .is_none());

        assert!(find_event(&Email {
            sender: "Spammer <spam@example.edu>",
            subject: "Invitation: Meeting                                        xkviin385l @ Fri Jul 18",
            texts: &["We are interested in your products and services."],
            has_ics: true,
            ics_method: Some("REQUEST"),
            ..Default::default()
        })
        .is_none());
    }

    #[test]
    fn keeps_google_calendar_invites_with_unsubscribe_and_flight_checkin_reminders() {
        let gcal = find_event(&Email {
            sender: "Alex <alex@example.com>",
            subject: "Invitation: Weekly Planning @ Wed 4 Jun 2026 10:00 - 11:00 (BST)",
            texts: &["You have been invited to the following event."],
            has_unsubscribe: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(gcal.kind, EventKind::Meeting);
        assert_eq!(gcal.stage, EventStage::Invited);

        let flight = find_event(&Email {
            sender: "Booking.com <noreply@booking.com>",
            subject: "Check in to your Lisbon flight",
            texts: &["Online check-in is now open for your flight tomorrow."],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(flight.kind, EventKind::Reservation);
        assert_eq!(flight.stage, EventStage::Reminder);
    }

    #[test]
    fn authoritative_ics_cancel_overrides_schema_org_and_extracts_iso_and_nested_tz() {
        let html = r#"<script type="application/ld+json">{"@type":"Event","name":"Launch Sync","startDate":"2026-07-01T14:00:00Z"}</script>"#;
        let event = find_event(&Email {
            sender: "Alice <alice@example.com>",
            subject: "Launch Sync",
            texts: &["Starts 2026-07-01T14:00:00Z in America/Argentina/Buenos_Aires"],
            html: Some(html),
            has_ics: true,
            ics_method: Some("CANCEL"),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(event.stage, EventStage::Cancelled);
        assert_eq!(
            event.timezone_text.as_deref(),
            Some("America/Argentina/Buenos_Aires")
        );

        let (when, tz) = extract::extract_when_and_tz(
            "Launch Sync",
            "Meeting at 2026-07-01T14:30:00Z (America/Argentina/Buenos_Aires)",
        );
        assert_eq!(when.as_deref(), Some("2026-07-01T14:30:00Z"));
        assert_eq!(tz.as_deref(), Some("America/Argentina/Buenos_Aires"));
    }
}
