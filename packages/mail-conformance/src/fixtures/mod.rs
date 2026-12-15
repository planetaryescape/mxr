//! Modular RFC-anchored email fixtures for the conformance suite.

pub mod core;
pub mod mime_torture;
pub mod profiles;
pub mod security;
pub mod threading;

pub use core::{
    make_simple_eml, seed_baseline_core, MSG_MALFORMED_MINIMAL, MSG_MISSING_DATE,
    MSG_MULTIPART_ATTACH, MSG_NESTED_RFC822, MSG_PLAIN_1, MSG_RFC2047_ADJACENT_AND_SPLIT,
    MSG_RFC2047_UTF8, MSG_RFC2231_CONTINUATION, MSG_RFC5322_ADDRESS_EDGE, MSG_RFC6532_RAW_UTF8,
    RFC2231_BINARY_PAYLOAD, RFC2231_EXPECTED_FILENAME,
};
pub use mime_torture::{
    build_deep_mime_bomb, build_uw_imap_torture, MSG_EMPTY_PLAIN_RICH_HTML, MSG_FORMAT_FLOWED,
    MSG_INVALID_UTF8_RECOVERY, MSG_LEGACY_CHARSETS_SHIFT_JIS, MSG_MISSING_CLOSING_BOUNDARY,
    MSG_MULTIPART_RELATED_CID, MSG_OBS_HEADER_COLON_SPACE, MSG_QP_EDGE, MSG_WINDOWS_1252_AS_LATIN1,
};
pub use profiles::{MSG_IMIP_INVITE, MSG_PGP_ENCRYPTED, MSG_PGP_SIGNED, MSG_SMIME_SIGNED_WRAPPED};
pub use security::{
    build_efail_multipart_msg, build_unsubscribe_oneclick_live, build_unsubscribe_ssrf_msg,
    build_xss_and_tracking_msg, MSG_BIDI_RTL_SPOOF, MSG_DUPLICATE_FROM_AND_SENDER,
    MSG_FORGED_AUTH_RESULTS, MSG_HOSTILE_XSS_AND_INJECTION, MSG_MAILSPLOIT_CRLF,
    MSG_MAILSPLOIT_NUL, MSG_PATH_TRAVERSAL_ATTACHMENTS, MSG_UNSUBSCRIBE_MAILTO_INJECT,
    MSG_UNSUBSCRIBE_ONECLICK,
};
pub use threading::{
    build_cycle_and_self_reference, build_distinct_subject_references_chain,
    build_duplicate_message_ids, build_in_reply_to_vs_references_conflict,
    build_localized_subject_prefixes, build_phantom_root_late_arrival, build_phantom_root_siblings,
    build_subject_separation_and_headerless_reply, deliver_thread_fixtures, ThreadFixtureMessage,
};
