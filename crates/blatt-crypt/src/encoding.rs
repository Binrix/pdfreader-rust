//! How PDF files write text: in Unicode or in PDFDocEncoding, in which passwords are encrypted up
//! to revision 4.

/// Encodes a text in PDFDocEncoding, or returns `None` if that lacks one of the characters.
pub fn encode_pdf_doc(text: &str) -> Option<Vec<u8>> {
    let encode = |c| (0..=u8::MAX).find(|&b| pdf_doc_char(b) == c);
    text.chars().map(encode).collect()
}

/// Decodes a PDF text string: UTF-16 or UTF-8 with byte order mark, else PDFDocEncoding.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c));
        return char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    bytes.iter().map(|&b| pdf_doc_char(b)).collect()
}

/// Encodes a text so that [`decode_text`] and all other readers get it back: as it is if it is plain
/// ASCII, and otherwise in UTF-16.
pub fn encode_text(text: &str) -> Vec<u8> {
    // Some control characters mean something else in PDFDocEncoding.
    let is_plain = |b: u8| matches!(b, b'\t' | b'\n' | b'\r' | b' '..=b'~');
    if text.bytes().all(is_plain) {
        return text.into();
    }
    let units = text.encode_utf16().flat_map(u16::to_be_bytes);
    [0xFE, 0xFF].into_iter().chain(units).collect()
}

/// Returns the character that `b` stands for in PDFDocEncoding.
pub fn pdf_doc_char(b: u8) -> char {
    const LOW: [char; 8] = [
        '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}',
        '\u{02DC}',
    ];
    const HIGH: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}',
        '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}',
        '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}',
        '\u{0141}', '\u{0152}', '\u{0160}', '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}',
        '\u{0153}', '\u{0161}', '\u{017E}', '\u{FFFD}', '\u{20AC}',
    ];
    match b {
        0x18..=0x1F => LOW[usize::from(b - 0x18)],
        0x80..=0xA0 => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_text_strings() {
        assert_eq!(decode_text(b"Kapitel 1"), "Kapitel 1");
        assert_eq!(decode_text(&[0xFE, 0xFF, 0x00, 0xDC, 0x00, 0x62]), "Üb");
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, 0xC3, 0xA4]), "ä");
        assert_eq!(decode_text(&[0x84, 0xA0, 0xE4]), "—€ä");
    }

    #[test]
    fn every_text_can_be_encoded() {
        assert_eq!(encode_text("Why?\r(1)"), b"Why?\r(1)");
        assert_eq!(encode_text("ü"), [0xFE, 0xFF, 0x00, 0xFC]);
        for text in ["", "þÿ", "\u{18}", "Grün, 漢字 and 🙂\n"] {
            assert_eq!(decode_text(&encode_text(text)), text);
        }
    }

    #[test]
    fn encodes_what_it_decodes() {
        assert_eq!(encode_pdf_doc("aü€—").unwrap(), [b'a', 0xFC, 0xA0, 0x84]);
        assert_eq!(encode_pdf_doc("Ω"), None);
        // Not the control character, which looks like the bullet in this encoding.
        assert_eq!(encode_pdf_doc("\u{80}"), None);
        for b in 0..=u8::MAX {
            let decoded = pdf_doc_char(b).to_string();
            assert_eq!(encode_pdf_doc(&decoded).unwrap(), [b], "{b:#x}");
        }
    }
}
