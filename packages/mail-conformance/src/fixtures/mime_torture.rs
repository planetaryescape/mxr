//! MIME torture, legacy charset, encoding edge cases, and parser resilience fixtures.

use std::fmt::Write as _;

/// Builds a 6-level deeply nested MIME torture message inspired by Mark Crispin's UW-IMAP MIME torture test (`<torture-uw-1@conformance.test>`).
///
/// Contains `TORTURE-TOP-TOKEN` at level 1 and `TORTURE-LEAF-6` at the deepest level 6 leaf,
/// traversing `multipart/mixed`, nested `message/rfc822`, `multipart/alternative`,
/// `multipart/parallel`, and binary attachments.
pub fn build_uw_imap_torture() -> Vec<u8> {
    concat!(
        "From: Mark Torture <torture@example.org>\r\n",
        "To: Conformance User <user@conformance.test>\r\n",
        "Subject: UW-IMAP inspired 6-level MIME torture test\r\n",
        "Date: Tue, 15 Dec 2026 11:00:00 +0000\r\n",
        "Message-ID: <torture-uw-1@conformance.test>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"uw-l1\"\r\n",
        "\r\n",
        "This is a MIME-encapsulated torture test message.\r\n",
        "--uw-l1\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "TORTURE-TOP-TOKEN: Level 1 plain text preamble.\r\n",
        "--uw-l1\r\n",
        "Content-Type: message/rfc822\r\n",
        "\r\n",
        "From: Embedded Digest <digest-l2@example.org>\r\n",
        "To: Conformance User <user@conformance.test>\r\n",
        "Subject: Level 2 embedded RFC822 message\r\n",
        "Date: Tue, 15 Dec 2026 10:55:00 +0000\r\n",
        "Message-ID: <torture-uw-inner-l2@conformance.test>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"uw-l2\"\r\n",
        "\r\n",
        "--uw-l2\r\n",
        "Content-Type: application/octet-stream; name=\"level2.bin\"\r\n",
        "Content-Disposition: attachment; filename=\"level2.bin\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "TEVWRUwyQklO\r\n",
        "--uw-l2\r\n",
        "Content-Type: multipart/alternative; boundary=\"uw-l3\"\r\n",
        "\r\n",
        "--uw-l3\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "Level 3 plain text alternative.\r\n",
        "--uw-l3\r\n",
        "Content-Type: multipart/parallel; boundary=\"uw-l4\"\r\n",
        "\r\n",
        "--uw-l4\r\n",
        "Content-Type: audio/basic; name=\"tone.au\"\r\n",
        "Content-Disposition: attachment; filename=\"tone.au\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "LnNuZAAAABg=\r\n",
        "--uw-l4\r\n",
        "Content-Type: message/rfc822\r\n",
        "\r\n",
        "From: Deep Digest <digest-l5@example.org>\r\n",
        "To: Conformance User <user@conformance.test>\r\n",
        "Subject: Level 5 deeply nested RFC822 message\r\n",
        "Date: Tue, 15 Dec 2026 10:50:00 +0000\r\n",
        "Message-ID: <torture-uw-inner-l5@conformance.test>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"uw-l5\"\r\n",
        "\r\n",
        "--uw-l5\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "Level 5 inner preface.\r\n",
        "--uw-l5\r\n",
        "Content-Type: multipart/alternative; boundary=\"uw-l6\"\r\n",
        "\r\n",
        "--uw-l6\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "Deepest plain leaf marker: TORTURE-LEAF-6.\r\n",
        "--uw-l6\r\n",
        "Content-Type: text/html; charset=utf-8\r\n",
        "\r\n",
        "<html><body><p>Deepest HTML leaf marker: <strong>TORTURE-LEAF-6</strong>.</p></body></html>\r\n",
        "--uw-l6--\r\n",
        "--uw-l5--\r\n",
        "--uw-l4--\r\n",
        "--uw-l3--\r\n",
        "--uw-l2--\r\n",
        "--uw-l1\r\n",
        "Content-Type: application/pdf; name=\"outer-summary.pdf\"\r\n",
        "Content-Disposition: attachment; filename=\"outer-summary.pdf\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "JVBERi0xLjQKJVdvb2QK\r\n",
        "--uw-l1--\r\n",
    )
    .as_bytes()
    .to_vec()
}

/// Builds a `depth`-deep nested `multipart/mixed` message ending in a `text/plain` leaf (`<torture-depth-bomb@conformance.test>`).
pub fn build_deep_mime_bomb(depth: usize) -> Vec<u8> {
    let mut out = String::with_capacity(depth.saturating_mul(96).saturating_add(512));
    out.push_str("From: Depth Tester <depth@example.org>\r\n");
    out.push_str("To: Conformance User <user@conformance.test>\r\n");
    let _ = write!(out, "Subject: Deep MIME nesting depth {depth}\r\n");
    out.push_str("Date: Tue, 15 Dec 2026 11:05:00 +0000\r\n");
    out.push_str("Message-ID: <torture-depth-bomb@conformance.test>\r\n");
    out.push_str("MIME-Version: 1.0\r\n");

    if depth == 0 {
        out.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
        out.push_str("DEPTH_BOMB_LEAF_0\r\n");
        return out.into_bytes();
    }

    out.push_str("Content-Type: multipart/mixed; boundary=\"bomb-0\"\r\n\r\n");
    for level in 0..depth {
        let _ = write!(out, "--bomb-{level}\r\n");
        if level + 1 < depth {
            let next = level + 1;
            let _ = write!(
                out,
                "Content-Type: multipart/mixed; boundary=\"bomb-{next}\"\r\n\r\n"
            );
        } else {
            out.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
            let _ = write!(out, "DEPTH_BOMB_LEAF_{depth}\r\n");
        }
    }
    for level in (0..depth).rev() {
        let _ = write!(out, "--bomb-{level}--\r\n");
    }

    out.into_bytes()
}

/// Quoted-Printable edge cases: soft breaks, trailing LWSP before soft break, literal `=ZZ`, and UTF-8 `=C3=A9` (`<torture-qp-1@conformance.test>`).
pub const MSG_QP_EDGE: &str = concat!(
    "From: QP Tester <qp@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Quoted-Printable edge cases\r\n",
    "Date: Tue, 15 Dec 2026 11:10:00 +0000\r\n",
    "Message-ID: <torture-qp-1@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "Content-Transfer-Encoding: quoted-printable\r\n",
    "\r\n",
    "foo=\r\n",
    "bar\r\n",
    "baz=   \r\n",
    "qux\r\n",
    "literal =ZZ preserved\r\n",
    "caf=C3=A9\r\n",
);

/// Declared `iso-8859-1` payload containing Windows-1252 bytes `0x80` (`€`), `0x93`/`0x94` (`“”`), and `0x96` (`–`) (`<torture-win1252@conformance.test>`).
pub const MSG_WINDOWS_1252_AS_LATIN1: &[u8] = b"From: Legacy Mailer <win1252@example.org>\r\n\
To: Conformance User <user@conformance.test>\r\n\
Subject: Windows-1252 labelled as ISO-8859-1\r\n\
Date: Tue, 15 Dec 2026 11:15:00 +0000\r\n\
Message-ID: <torture-win1252@conformance.test>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=\"iso-8859-1\"\r\n\
Content-Transfer-Encoding: 8bit\r\n\
\r\n\
Price: \x8050 \x93quoted\x94 \x96 en-dash.\r\n";

/// Shift-JIS encoded Japanese body (`東京テスト`) (`<torture-sjis@conformance.test>`).
pub const MSG_LEGACY_CHARSETS_SHIFT_JIS: &[u8] = b"From: Tokyo Legacy <sjis@example.jp>\r\n\
To: Conformance User <user@conformance.test>\r\n\
Subject: Shift-JIS legacy charset test\r\n\
Date: Tue, 15 Dec 2026 11:20:00 +0000\r\n\
Message-ID: <torture-sjis@conformance.test>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=\"shift_jis\"\r\n\
Content-Transfer-Encoding: 8bit\r\n\
\r\n\
Shift-JIS payload: \x93\x8C\x8B\x9E\x83\x65\x83\x58\x83\x67\r\n";

/// UTF-8 body with stray invalid bytes `0xFF 0xFE` between readable markers (`<torture-bad-utf8@conformance.test>`).
pub const MSG_INVALID_UTF8_RECOVERY: &[u8] = b"From: Broken Encoder <badutf8@example.org>\r\n\
To: Conformance User <user@conformance.test>\r\n\
Subject: Invalid UTF-8 byte recovery\r\n\
Date: Tue, 15 Dec 2026 11:25:00 +0000\r\n\
Message-ID: <torture-bad-utf8@conformance.test>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=\"utf-8\"\r\n\
Content-Transfer-Encoding: 8bit\r\n\
\r\n\
BEFORE_BAD_BYTES \xFF\xFE AFTER_BAD_BYTES\r\n";

/// `multipart/alternative` wrapping `text/plain` and `multipart/related` with HTML `cid:` reference and inline PNG (`<torture-cid-1@conformance.test>`).
pub const MSG_MULTIPART_RELATED_CID: &str = concat!(
    "From: Brand Design <design@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Inline CID logo test\r\n",
    "Date: Tue, 15 Dec 2026 11:30:00 +0000\r\n",
    "Message-ID: <torture-cid-1@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/alternative; boundary=\"cid-alt\"\r\n",
    "\r\n",
    "--cid-alt\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Plain text fallback without inline logo.\r\n",
    "--cid-alt\r\n",
    "Content-Type: multipart/related; type=\"text/html\"; boundary=\"cid-rel\"\r\n",
    "\r\n",
    "--cid-rel\r\n",
    "Content-Type: text/html; charset=utf-8\r\n",
    "\r\n",
    "<html><body><p>Inline logo: <img src=\"cid:logo1@conformance.test\" alt=\"Logo\"></p></body></html>\r\n",
    "--cid-rel\r\n",
    "Content-Type: image/png; name=\"logo.png\"\r\n",
    "Content-ID: <logo1@conformance.test>\r\n",
    "Content-Disposition: inline; filename=\"logo.png\"\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\r\n",
    "--cid-rel--\r\n",
    "--cid-alt--\r\n",
);

/// `multipart/mixed` intentionally missing its closing `--b--` delimiter before EOF (`<torture-no-close@conformance.test>`).
pub const MSG_MISSING_CLOSING_BOUNDARY: &str = concat!(
    "From: Truncated Sender <trunc@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Truncated multipart without closing boundary\r\n",
    "Date: Tue, 15 Dec 2026 11:35:00 +0000\r\n",
    "Message-ID: <torture-no-close@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=\"b\"\r\n",
    "\r\n",
    "--b\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "RECOVERED_TRUNCATED_PART\r\n",
);

/// RFC 3676 `format=flowed; delsp=yes` body with flowed lines and `-- ` signature separator (`<torture-flowed@conformance.test>`).
pub const MSG_FORMAT_FLOWED: &str = concat!(
    "From: Flowed Author <flowed@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: RFC 3676 format=flowed sample\r\n",
    "Date: Tue, 15 Dec 2026 11:40:00 +0000\r\n",
    "Message-ID: <torture-flowed@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8; format=flowed; delsp=yes\r\n",
    "\r\n",
    "This paragraph is soft-wrapped across  \r\n",
    "multiple lines using RFC 3676 flowed  \r\n",
    "formatting.\r\n",
    "\r\n",
    "-- \r\n",
    "Flowed Signature\r\n",
);

/// `multipart/alternative` with a 0-byte `text/plain` part and visible HTML fallback (`<torture-empty-plain@conformance.test>`).
pub const MSG_EMPTY_PLAIN_RICH_HTML: &str = concat!(
    "From: Rich Mailer <rich@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject: Empty text/plain with rich HTML\r\n",
    "Date: Tue, 15 Dec 2026 11:45:00 +0000\r\n",
    "Message-ID: <torture-empty-plain@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/alternative; boundary=\"empty-plain-alt\"\r\n",
    "\r\n",
    "--empty-plain-alt\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "\r\n",
    "--empty-plain-alt\r\n",
    "Content-Type: text/html; charset=utf-8\r\n",
    "\r\n",
    "<html><body><p>VISIBLE_HTML_FALLBACK</p></body></html>\r\n",
    "--empty-plain-alt--\r\n",
);

/// RFC 5322 obsolete whitespace before the header field colon (`<torture-obs-colon@conformance.test>`).
pub const MSG_OBS_HEADER_COLON_SPACE: &str = concat!(
    "From : Obsolete Syntax <obscolon@example.org>\r\n",
    "To: Conformance User <user@conformance.test>\r\n",
    "Subject : Obsolete colon spacing\r\n",
    "Date: Tue, 15 Dec 2026 11:50:00 +0000\r\n",
    "Message-ID: <torture-obs-colon@conformance.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Tests RFC 5322 obs-optional whitespace before header colons.\r\n",
);
