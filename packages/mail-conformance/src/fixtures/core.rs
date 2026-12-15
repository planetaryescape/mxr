//! Baseline RFC 5322, RFC 2047, RFC 2231, and RFC 6532 email fixtures.

use crate::mailbox::ShadowMailboxStore;

/// Plain UTF-8 text baseline message (`<core-plain-1@conformance.test>`).
pub const MSG_PLAIN_1: &str = concat!(
    "From: Alice Rivera <alice@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Quarterly budget review\r\n",
    "Date: Tue, 15 Dec 2026 09:00:00 +0000\r\n",
    "Message-ID: <core-plain-1@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Please check the Q4 budget figures before Friday.\r\n",
);

/// RFC 2047 Base64 and Q-encoded UTF-8 headers with Base64 UTF-8 body (`<core-utf8-1@conformance.test>`).
pub const MSG_RFC2047_UTF8: &str = concat!(
    "From: =?UTF-8?B?SsO2cmcgTcO8bGxlcg==?= <jorg@example.de>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: =?UTF-8?Q?Caf=C3=A9_meeting_=E2=80=94_Z=C3=BCrich?=\r\n",
    "Date: Tue, 15 Dec 2026 09:15:00 +0000\r\n",
    "Message-ID: <core-utf8-1@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "R3J1w58gYXVzIFrDvHJpY2gg4oCUIG5hcndob2x0b2tlbjc3Cg==\r\n",
);

/// Multipart/mixed message containing multipart/alternative and a PDF attachment (`<core-multi-1@conformance.test>`).
pub const MSG_MULTIPART_ATTACH: &str = concat!(
    "From: Billing Desk <billing@vendor.example>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Invoice 2026-42 attached\r\n",
    "Date: Tue, 15 Dec 2026 09:30:00 +0000\r\n",
    "Message-ID: <core-multi-1@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=\"mix-42\"\r\n",
    "\r\n",
    "--mix-42\r\n",
    "Content-Type: multipart/alternative; boundary=\"alt-42\"\r\n",
    "\r\n",
    "--alt-42\r\n",
    "Content-Type: text/html; charset=utf-8\r\n",
    "\r\n",
    "<html><body><p>Your invoice <b>2026-42</b> is ready.</p></body></html>\r\n",
    "--alt-42\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Your invoice 2026-42 is ready for download.\r\n",
    "--alt-42--\r\n",
    "--mix-42\r\n",
    "Content-Type: application/pdf; name*0=\"invoice-\"; name*1=\"2026.pdf\"\r\n",
    "Content-Disposition: attachment; filename*=UTF-8''invoice-2026.pdf\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "JVBERi0xLjQKJVdvb2QK\r\n",
    "--mix-42--\r\n",
);

/// Minimal message with duplicate Subject headers, no Content-Type, and no Message-ID.
pub const MSG_MALFORMED_MINIMAL: &str = concat!(
    "From: legacy-sender@example.net\r\n",
    "Subject: Minimal header message\r\n",
    "Subject: Duplicate subject line\r\n",
    "Date: Tue, 15 Dec 2026 09:40:00 +0000\r\n",
    "\r\n",
    "Body with no Content-Type and no Message-ID.\r\n",
);

/// Multipart/mixed message containing a nested `message/rfc822` part (`<core-nested-1@conformance.test>`).
pub const MSG_NESTED_RFC822: &str = concat!(
    "From: Forwarder <fwd@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Nested RFC822 torture sample\r\n",
    "Date: Tue, 15 Dec 2026 09:45:00 +0000\r\n",
    "Message-ID: <core-nested-1@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=\"outer-1\"\r\n",
    "\r\n",
    "--outer-1\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Outer wrapper message.\r\n",
    "--outer-1\r\n",
    "Content-Type: message/rfc822\r\n",
    "\r\n",
    "From: inner@example.org\r\n",
    "Subject: Inner attached email\r\n",
    "Message-ID: <inner-rfc822@conformance.test>\r\n",
    "\r\n",
    "Inner payload line.\r\n",
    "--outer-1--\r\n",
);

/// RFC 6532 message with unencoded raw UTF-8 bytes in `From:`, `To:`, and `Subject:` (`<core-raw-utf8@conformance.test>`).
pub const MSG_RFC6532_RAW_UTF8: &str = concat!(
    "From: Søren Kierkegaard <soren@example.dk>\r\n",
    "To: Åsa Lindström <user@conformance.test>\r\n",
    "Subject: Raw UTF-8 Café 東京 🚀\r\n",
    "Date: Tue, 15 Dec 2026 09:20:00 +0000\r\n",
    "Message-ID: <core-raw-utf8@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Raw UTF-8 headers without RFC 2047 encoding: Søren, Café, 東京, 🚀.\r\n",
);

/// RFC 2047 edge cases: folded LWSP between adjacent encoded-words, space before plain text, and split 4-byte UTF-8 emoji (`<core-2047-edge@conformance.test>`).
pub const MSG_RFC2047_ADJACENT_AND_SPLIT: &str = concat!(
    "From: =?UTF-8?Q?Hello?= World <edge2047@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: =?UTF-8?Q?Hello?= \r\n",
    " =?UTF-8?Q?World?= / =?UTF-8?Q?Hello?= World / =?UTF-8?B?8J8=?= =?UTF-8?B?moA=?=\r\n",
    "Date: Tue, 15 Dec 2026 09:25:00 +0000\r\n",
    "Message-ID: <core-2047-edge@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "RFC 2047 adjacent encoded-words, plain text whitespace, and split UTF-8 rocket emoji.\r\n",
);

/// Expected exact decoded binary bytes for the attachment in [`MSG_RFC2231_CONTINUATION`].
pub const RFC2231_BINARY_PAYLOAD: &[u8] = b"%PDF-1.4\n\x00\xff\xfeBINPAYLOAD\n";

/// Expected decoded filename for the attachment in [`MSG_RFC2231_CONTINUATION`].
pub const RFC2231_EXPECTED_FILENAME: &str = "日本語_レポート.pdf";

/// Pure RFC 2231 percent-encoded parameter continuation with no legacy `filename=` fallback (`<core-2231-cont@conformance.test>`).
pub const MSG_RFC2231_CONTINUATION: &str = concat!(
    "From: Reports Desk <reports@example.jp>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Quarterly Japanese PDF report\r\n",
    "Date: Tue, 15 Dec 2026 09:32:00 +0000\r\n",
    "Message-ID: <core-2231-cont@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=\"rfc2231-bound\"\r\n",
    "\r\n",
    "--rfc2231-bound\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Attached is the RFC 2231 continuation binary PDF fixture.\r\n",
    "--rfc2231-bound\r\n",
    "Content-Type: application/pdf\r\n",
    "Content-Disposition: attachment;\r\n",
    " filename*0*=utf-8''%E6%97%A5%E6%9C%AC%E8%AA%9E_;\r\n",
    " filename*1*=%E3%83%AC%E3%83%9D%E3%83%BC%E3%83%88.pdf\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "JVBERi0xLjQKAP/+QklOUEFZTE9BRAo=\r\n",
    "--rfc2231-bound--\r\n",
);

/// RFC 5322 group address syntax, nested comments, and obsolete two-digit year date (`<core-5322-addr@conformance.test>`).
pub const MSG_RFC5322_ADDRESS_EDGE: &str = concat!(
    "From: \"Sender, Primary\" (Main (Dept)) <sender@example.org>\r\n",
    "To: Undisclosed recipients:;\r\n",
    "Cc: Team: \"Doe, John\" (Work (EU)) <john@example.org>, Bob <bob@example.org>;\r\n",
    "Subject: RFC 5322 group syntax and obsolete date\r\n",
    "Date: Mon, 1 Jan 99 12:00:00 EST (old)\r\n",
    "Message-ID: <core-5322-addr@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Verifies RFC 5322 group addresses, nested comments, and obsolete 2-digit year dates.\r\n",
);

/// Message completely omitting a `Date:` header so clients must fall back to IMAP `INTERNALDATE` (`<core-no-date@conformance.test>`).
pub const MSG_MISSING_DATE: &str = concat!(
    "From: Timeless Sender <nodate@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Message without a Date header\r\n",
    "Message-ID: <core-no-date@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "This message omits Date and relies on IMAP INTERNALDATE.\r\n",
);

/// Seeds the three baseline core messages into `INBOX` of a [`ShadowMailboxStore`].
pub fn seed_baseline_core(store: &ShadowMailboxStore) {
    store.deliver(
        "INBOX",
        MSG_PLAIN_1.as_bytes().to_vec(),
        &[],
        "15-Dec-2026 09:00:00 +0000",
    );
    store.deliver(
        "INBOX",
        MSG_RFC2047_UTF8.as_bytes().to_vec(),
        &["\\Seen"],
        "15-Dec-2026 09:15:00 +0000",
    );
    store.deliver(
        "INBOX",
        MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
        &[],
        "15-Dec-2026 09:30:00 +0000",
    );
}

/// Builds a simple UTF-8 `text/plain` RFC 5322 message with `\r\n` line endings.
pub fn make_simple_eml(
    from: &str,
    subject: &str,
    msg_id: &str,
    date: &str,
    extra_headers: &str,
    body: &str,
) -> Vec<u8> {
    format!(
        "From: {from}\r\n\
         To: Conformance User <user@conformance.test>\r\n\
         Subject: {subject}\r\n\
         Date: {date}\r\n\
         Message-ID: {msg_id}\r\n\
         {extra_headers}\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         {body}\r\n"
    )
    .into_bytes()
}
