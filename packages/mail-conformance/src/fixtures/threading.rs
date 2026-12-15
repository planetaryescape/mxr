//! Threading conformance fixture builders covering RFC 5256 and JWZ edge cases.

use crate::fixtures::core::make_simple_eml;
use crate::mailbox::ShadowMailboxStore;

/// One synthetic message ready to deliver into a [`ShadowMailboxStore`] for threading tests.
#[derive(Debug, Clone)]
pub struct ThreadFixtureMessage {
    pub raw: Vec<u8>,
    pub message_id: &'static str,
    pub internal_date: &'static str,
    pub flags: &'static [&'static str],
}

/// Delivers a slice of [`ThreadFixtureMessage`] entries into `mailbox` in order.
pub fn deliver_thread_fixtures(
    store: &ShadowMailboxStore,
    mailbox: &str,
    messages: &[ThreadFixtureMessage],
) {
    for msg in messages {
        store.deliver(mailbox, msg.raw.clone(), msg.flags, msg.internal_date);
    }
}

/// Builds a 3-message `References` chain where every message has a completely distinct `Subject:`.
pub fn build_distinct_subject_references_chain() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "alice@example.org",
                "Q4 launch plan",
                "<thr-chain-1@conformance.test>",
                "Tue, 15 Dec 2026 08:00:00 +0000",
                "",
                "Initial launch plan root.",
            ),
            message_id: "<thr-chain-1@conformance.test>",
            internal_date: "15-Dec-2026 08:00:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "bob@example.org",
                "Budget sign-off",
                "<thr-chain-2@conformance.test>",
                "Tue, 15 Dec 2026 08:10:00 +0000",
                "In-Reply-To: <thr-chain-1@conformance.test>\r\n\
                 References: <thr-chain-1@conformance.test>\r\n",
                "Changed subject while replying in the same References chain.",
            ),
            message_id: "<thr-chain-2@conformance.test>",
            internal_date: "15-Dec-2026 08:10:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "carol@example.org",
                "Final go-live checklist",
                "<thr-chain-3@conformance.test>",
                "Tue, 15 Dec 2026 08:20:00 +0000",
                "In-Reply-To: <thr-chain-2@conformance.test>\r\n\
                 References: <thr-chain-1@conformance.test> <thr-chain-2@conformance.test>\r\n",
                "Third distinct subject linked via References.",
            ),
            message_id: "<thr-chain-3@conformance.test>",
            internal_date: "15-Dec-2026 08:20:00 +0000",
            flags: &[],
        },
    ]
}

/// Builds two distinct-subject sibling replies arriving out-of-order under a missing phantom root (`<thr-phantom-root@conformance.test>`).
pub fn build_phantom_root_siblings() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "bob@example.org",
                "Billing follow-up on phase 1",
                "<thr-phantom-child-b@conformance.test>",
                "Tue, 15 Dec 2026 08:20:00 +0000",
                "In-Reply-To: <thr-phantom-root@conformance.test>\r\n\
                 References: <thr-phantom-root@conformance.test>\r\n",
                "Sibling reply B arrived first.",
            ),
            message_id: "<thr-phantom-child-b@conformance.test>",
            internal_date: "15-Dec-2026 08:20:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "carol@example.org",
                "Legal review for phase 1",
                "<thr-phantom-child-a@conformance.test>",
                "Tue, 15 Dec 2026 08:10:00 +0000",
                "In-Reply-To: <thr-phantom-root@conformance.test>\r\n\
                 References: <thr-phantom-root@conformance.test>\r\n",
                "Sibling reply A arrived second.",
            ),
            message_id: "<thr-phantom-child-a@conformance.test>",
            internal_date: "15-Dec-2026 08:10:00 +0000",
            flags: &[],
        },
    ]
}

/// Builds the missing phantom root (`<thr-phantom-root@conformance.test>`) for late-arrival merge tests.
pub fn build_phantom_root_late_arrival() -> ThreadFixtureMessage {
    ThreadFixtureMessage {
        raw: make_simple_eml(
            "alice@example.org",
            "Phase 1 kickoff",
            "<thr-phantom-root@conformance.test>",
            "Tue, 15 Dec 2026 08:00:00 +0000",
            "",
            "Original root message arriving after its children.",
        ),
        message_id: "<thr-phantom-root@conformance.test>",
        internal_date: "15-Dec-2026 08:00:00 +0000",
        flags: &[],
    }
}

/// Builds cyclic `References` chains (2-node and 3-node) plus a self-referencing message.
pub fn build_cycle_and_self_reference() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "a@example.org",
                "Cycle A",
                "<thr-cyc-a@conformance.test>",
                "Tue, 15 Dec 2026 08:00:00 +0000",
                "In-Reply-To: <thr-cyc-b@conformance.test>\r\n\
                 References: <thr-cyc-b@conformance.test>\r\n",
                "Two-node cycle A.",
            ),
            message_id: "<thr-cyc-a@conformance.test>",
            internal_date: "15-Dec-2026 08:00:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "b@example.org",
                "Cycle B",
                "<thr-cyc-b@conformance.test>",
                "Tue, 15 Dec 2026 08:05:00 +0000",
                "In-Reply-To: <thr-cyc-a@conformance.test>\r\n\
                 References: <thr-cyc-a@conformance.test>\r\n",
                "Two-node cycle B.",
            ),
            message_id: "<thr-cyc-b@conformance.test>",
            internal_date: "15-Dec-2026 08:05:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "c@example.org",
                "Self ref",
                "<thr-self-ref@conformance.test>",
                "Tue, 15 Dec 2026 08:10:00 +0000",
                "In-Reply-To: <thr-self-ref@conformance.test>\r\n\
                 References: <thr-self-ref@conformance.test>\r\n",
                "Self-referencing message.",
            ),
            message_id: "<thr-self-ref@conformance.test>",
            internal_date: "15-Dec-2026 08:10:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "d@example.org",
                "Tri-cycle 1",
                "<thr-cyc3-1@conformance.test>",
                "Tue, 15 Dec 2026 08:15:00 +0000",
                "In-Reply-To: <thr-cyc3-3@conformance.test>\r\n\
                 References: <thr-cyc3-2@conformance.test> <thr-cyc3-3@conformance.test>\r\n",
                "Three-node cycle node 1.",
            ),
            message_id: "<thr-cyc3-1@conformance.test>",
            internal_date: "15-Dec-2026 08:15:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "e@example.org",
                "Tri-cycle 2",
                "<thr-cyc3-2@conformance.test>",
                "Tue, 15 Dec 2026 08:16:00 +0000",
                "In-Reply-To: <thr-cyc3-1@conformance.test>\r\n\
                 References: <thr-cyc3-1@conformance.test>\r\n",
                "Three-node cycle node 2.",
            ),
            message_id: "<thr-cyc3-2@conformance.test>",
            internal_date: "15-Dec-2026 08:16:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "f@example.org",
                "Tri-cycle 3",
                "<thr-cyc3-3@conformance.test>",
                "Tue, 15 Dec 2026 08:17:00 +0000",
                "In-Reply-To: <thr-cyc3-2@conformance.test>\r\n\
                 References: <thr-cyc3-2@conformance.test>\r\n",
                "Three-node cycle node 3.",
            ),
            message_id: "<thr-cyc3-3@conformance.test>",
            internal_date: "15-Dec-2026 08:17:00 +0000",
            flags: &[],
        },
    ]
}

/// Builds two header-distinct threads sharing the same `Subject:` plus a genuine headerless `Re:` reply pair.
pub fn build_subject_separation_and_headerless_reply() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "a@example.org",
                "Status update",
                "<thr-sep-1a@conformance.test>",
                "Tue, 15 Dec 2026 08:00:00 +0000",
                "",
                "Header-distinct thread 1 root.",
            ),
            message_id: "<thr-sep-1a@conformance.test>",
            internal_date: "15-Dec-2026 08:00:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "b@example.org",
                "Re: Status update",
                "<thr-sep-1b@conformance.test>",
                "Tue, 15 Dec 2026 08:05:00 +0000",
                "In-Reply-To: <thr-sep-1a@conformance.test>\r\n\
                 References: <thr-sep-1a@conformance.test>\r\n",
                "Header-distinct thread 1 reply.",
            ),
            message_id: "<thr-sep-1b@conformance.test>",
            internal_date: "15-Dec-2026 08:05:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "c@example.org",
                "Status update",
                "<thr-sep-2a@conformance.test>",
                "Tue, 15 Dec 2026 08:10:00 +0000",
                "",
                "Header-distinct thread 2 root with the same subject.",
            ),
            message_id: "<thr-sep-2a@conformance.test>",
            internal_date: "15-Dec-2026 08:10:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "d@example.org",
                "Re: Status update",
                "<thr-sep-2b@conformance.test>",
                "Tue, 15 Dec 2026 08:15:00 +0000",
                "In-Reply-To: <thr-sep-2a@conformance.test>\r\n\
                 References: <thr-sep-2a@conformance.test>\r\n",
                "Header-distinct thread 2 reply.",
            ),
            message_id: "<thr-sep-2b@conformance.test>",
            internal_date: "15-Dec-2026 08:15:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "e@example.org",
                "Weekly standup notes",
                "<thr-hdrless-root@conformance.test>",
                "Tue, 15 Dec 2026 08:20:00 +0000",
                "",
                "Root message for headerless reply fallback.",
            ),
            message_id: "<thr-hdrless-root@conformance.test>",
            internal_date: "15-Dec-2026 08:20:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "f@example.org",
                "Re: Weekly standup notes",
                "<thr-hdrless-reply@conformance.test>",
                "Tue, 15 Dec 2026 08:25:00 +0000",
                "",
                "Real headerless Re: reply without In-Reply-To or References.",
            ),
            message_id: "<thr-hdrless-reply@conformance.test>",
            internal_date: "15-Dec-2026 08:25:00 +0000",
            flags: &[],
        },
    ]
}

/// Builds a thread testing localized subject prefixes (`AW:`, `SV:`, `Re[2]:`) without threading headers.
pub fn build_localized_subject_prefixes() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "alice@example.org",
                "Quarterly roadmap",
                "<thr-loc-root@conformance.test>",
                "Tue, 15 Dec 2026 09:00:00 +0000",
                "",
                "Localized prefix thread root.",
            ),
            message_id: "<thr-loc-root@conformance.test>",
            internal_date: "15-Dec-2026 09:00:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "hans@example.de",
                "AW: Quarterly roadmap",
                "<thr-loc-aw@conformance.test>",
                "Tue, 15 Dec 2026 09:05:00 +0000",
                "",
                "German AW: reply without References.",
            ),
            message_id: "<thr-loc-aw@conformance.test>",
            internal_date: "15-Dec-2026 09:05:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "astrid@example.se",
                "SV: Quarterly roadmap",
                "<thr-loc-sv@conformance.test>",
                "Tue, 15 Dec 2026 09:10:00 +0000",
                "",
                "Nordic SV: reply without References.",
            ),
            message_id: "<thr-loc-sv@conformance.test>",
            internal_date: "15-Dec-2026 09:10:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "carol@example.org",
                "Re[2]: Quarterly roadmap",
                "<thr-loc-re2@conformance.test>",
                "Tue, 15 Dec 2026 09:15:00 +0000",
                "",
                "Numbered Re[2]: reply without References.",
            ),
            message_id: "<thr-loc-re2@conformance.test>",
            internal_date: "15-Dec-2026 09:15:00 +0000",
            flags: &[],
        },
    ]
}

/// Builds two distinct messages sharing an identical `Message-ID` plus a child replying to that ID.
pub fn build_duplicate_message_ids() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "alice@example.org",
                "Duplicate ID copy one",
                "<thr-dup-id@conformance.test>",
                "Tue, 15 Dec 2026 09:30:00 +0000",
                "",
                "First delivery using duplicate Message-ID.",
            ),
            message_id: "<thr-dup-id@conformance.test>",
            internal_date: "15-Dec-2026 09:30:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "bob@example.org",
                "Duplicate ID copy two",
                "<thr-dup-id@conformance.test>",
                "Tue, 15 Dec 2026 09:31:00 +0000",
                "",
                "Second distinct delivery colliding on the same Message-ID.",
            ),
            message_id: "<thr-dup-id@conformance.test>",
            internal_date: "15-Dec-2026 09:31:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "carol@example.org",
                "Re: Duplicate ID copy one",
                "<thr-dup-child@conformance.test>",
                "Tue, 15 Dec 2026 09:35:00 +0000",
                "In-Reply-To: <thr-dup-id@conformance.test>\r\n\
                 References: <thr-dup-id@conformance.test>\r\n",
                "Reply targeting the duplicated Message-ID.",
            ),
            message_id: "<thr-dup-child@conformance.test>",
            internal_date: "15-Dec-2026 09:35:00 +0000",
            flags: &[],
        },
    ]
}

/// Builds two roots and a reply whose `References` and `In-Reply-To` conflict to verify RFC 5256 precedence.
pub fn build_in_reply_to_vs_references_conflict() -> Vec<ThreadFixtureMessage> {
    vec![
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "alice@example.org",
                "Alpha architecture thread",
                "<thr-conflict-ref-root@conformance.test>",
                "Tue, 15 Dec 2026 09:40:00 +0000",
                "",
                "Root named in References.",
            ),
            message_id: "<thr-conflict-ref-root@conformance.test>",
            internal_date: "15-Dec-2026 09:40:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "bob@example.org",
                "Beta release thread",
                "<thr-conflict-irt-root@conformance.test>",
                "Tue, 15 Dec 2026 09:41:00 +0000",
                "",
                "Root named in In-Reply-To.",
            ),
            message_id: "<thr-conflict-irt-root@conformance.test>",
            internal_date: "15-Dec-2026 09:41:00 +0000",
            flags: &[],
        },
        ThreadFixtureMessage {
            raw: make_simple_eml(
                "carol@example.org",
                "Conflicting parent headers",
                "<thr-conflict-child@conformance.test>",
                "Tue, 15 Dec 2026 09:45:00 +0000",
                "References: <thr-conflict-ref-root@conformance.test>\r\n\
                 In-Reply-To: <thr-conflict-irt-root@conformance.test>\r\n",
                "References points to Alpha while In-Reply-To points to Beta.",
            ),
            message_id: "<thr-conflict-child@conformance.test>",
            internal_date: "15-Dec-2026 09:45:00 +0000",
            flags: &[],
        },
    ]
}
