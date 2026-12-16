const MUTF7_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

fn flush_utf16be_as_mutf7(utf16be: &mut Vec<u8>, out: &mut String) {
    if utf16be.is_empty() {
        return;
    }
    out.push('&');
    for chunk in utf16be.chunks(3) {
        let b0 = usize::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, usize::from);
        let b2 = chunk.get(2).copied().map_or(0, usize::from);

        out.push(char::from(MUTF7_ALPHABET[b0 >> 2]));
        out.push(char::from(MUTF7_ALPHABET[((b0 & 0x03) << 4) | (b1 >> 4)]));
        if chunk.len() >= 2 {
            out.push(char::from(MUTF7_ALPHABET[((b1 & 0x0F) << 2) | (b2 >> 6)]));
        }
        if chunk.len() == 3 {
            out.push(char::from(MUTF7_ALPHABET[b2 & 0x3F]));
        }
    }
    out.push('-');
    utf16be.clear();
}

pub(crate) fn encode_mutf7(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_utf16be = Vec::new();
    let mut utf16_buf = [0u16; 2];

    for ch in input.chars() {
        if ('\x20'..='\x7e').contains(&ch) {
            flush_utf16be_as_mutf7(&mut pending_utf16be, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            for unit in ch.encode_utf16(&mut utf16_buf) {
                pending_utf16be.extend_from_slice(&unit.to_be_bytes());
            }
        }
    }
    flush_utf16be_as_mutf7(&mut pending_utf16be, &mut out);
    out
}

fn decode_b64_byte(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b',' => Some(63),
        _ => None,
    }
}

fn decode_modified_base64_utf16be(encoded: &str) -> Option<String> {
    if encoded.is_empty() {
        return None;
    }

    let mut bit_buf: u32 = 0;
    let mut bits: u32 = 0;
    let mut bytes = Vec::with_capacity((encoded.len() * 6) / 8);

    for &byte in encoded.as_bytes() {
        let value = decode_b64_byte(byte)?;
        bit_buf = (bit_buf << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(((bit_buf >> bits) & 0xFF) as u8);
        }
    }

    if bits >= 6 || (bits > 0 && (bit_buf & ((1 << bits) - 1)) != 0) {
        return None;
    }
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return None;
    }

    let (pairs, _) = bytes.as_chunks::<2>();
    let units = pairs.iter().map(|&pair| u16::from_be_bytes(pair));
    let mut decoded = String::new();
    for ch in char::decode_utf16(units) {
        decoded.push(ch.ok()?);
    }
    Some(decoded)
}

pub(crate) fn decode_mutf7(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        if let Some(after_dash) = after_amp.strip_prefix('-') {
            out.push('&');
            rest = after_dash;
        } else if let Some(dash_idx) = after_amp.find('-') {
            let encoded = &after_amp[..dash_idx];
            if let Some(decoded) = decode_modified_base64_utf16be(encoded) {
                out.push_str(&decoded);
                rest = &after_amp[dash_idx + 1..];
            } else {
                out.push('&');
                rest = after_amp;
            }
        } else {
            out.push('&');
            rest = after_amp;
        }
    }

    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::{decode_mutf7, encode_mutf7};

    #[test]
    fn encodes_and_decodes_ampersands() {
        assert_eq!(encode_mutf7("R&D"), "R&-D");
        assert_eq!(decode_mutf7("R&-D"), "R&D");
        assert_eq!(encode_mutf7("&&"), "&-&-");
        assert_eq!(decode_mutf7("&-&-"), "&&");
        assert_eq!(encode_mutf7("&"), "&-");
        assert_eq!(decode_mutf7("&-"), "&");
        assert_eq!(encode_mutf7("INBOX"), "INBOX");
        assert_eq!(decode_mutf7("INBOX"), "INBOX");
    }

    #[test]
    fn encodes_and_decodes_latin_diacritics() {
        assert_eq!(encode_mutf7("Café"), "Caf&AOk-");
        assert_eq!(decode_mutf7("Caf&AOk-"), "Café");
        assert_eq!(encode_mutf7("Entwürfe"), "Entw&APw-rfe");
        assert_eq!(decode_mutf7("Entw&APw-rfe"), "Entwürfe");
    }

    #[test]
    fn encodes_and_decodes_cjk_and_rfc3501_examples() {
        assert_eq!(encode_mutf7("~peter/mail/日本語"), "~peter/mail/&ZeVnLIqe-");
        assert_eq!(decode_mutf7("~peter/mail/&ZeVnLIqe-"), "~peter/mail/日本語");

        let chinese = "收件箱/重要";
        let encoded = encode_mutf7(chinese);
        assert!(encoded.is_ascii());
        assert_eq!(decode_mutf7(&encoded), chinese);
    }

    #[test]
    fn encodes_and_decodes_emoji_surrogate_pairs() {
        for sample in [
            "🎉",
            "Work 🚀/R&D",
            "Café ☕ & 🎉 Party",
            "🧪✨📬",
            "日本語&中文&🚀",
        ] {
            let encoded = encode_mutf7(sample);
            assert!(
                encoded.is_ascii(),
                "expected ASCII for {sample:?}, got {encoded:?}"
            );
            assert_eq!(decode_mutf7(&encoded), sample);
        }
    }

    #[test]
    fn encodes_and_decodes_modified_comma_alphabet_char() {
        let sample = "€\u{03FF}\u{FFFF}";
        let encoded = encode_mutf7(sample);
        assert!(encoded.contains(','), "expected comma in {encoded:?}");
        assert!(!encoded.contains('/'));
        assert!(!encoded.contains('='));
        assert_eq!(decode_mutf7(&encoded), sample);
    }

    #[test]
    fn decodes_malformed_inputs_gracefully() {
        assert_eq!(decode_mutf7("R&D"), "R&D");
        assert_eq!(decode_mutf7("trailing&"), "trailing&");
        assert_eq!(decode_mutf7("bad&!-tail"), "bad&!-tail");
        assert_eq!(decode_mutf7("short&A-tail"), "short&A-tail");
        assert_eq!(decode_mutf7("unterminated&AOk"), "unterminated&AOk");
        assert_eq!(decode_mutf7("R&D Caf&AOk-"), "R&D Café");
        assert_eq!(decode_mutf7("&2AA-"), "&2AA-");
    }
}
