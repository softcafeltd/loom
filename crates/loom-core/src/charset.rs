//! Text in the older character sets that servers still declare.

/// What windows-1252 puts at 0x80 to 0x9F, where Latin-1 has control codes.
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

/// The character set a Content-Type names, in lower case.
pub fn declared(content_type: &str) -> Option<String> {
    content_type.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        let is_charset = name.trim().eq_ignore_ascii_case("charset");
        is_charset.then(|| value.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
    })
}

/// `bytes` as text, when Loom knows `charset`. As in browsers, Latin-1 and
/// ASCII are read as windows-1252, and a byte order mark decides for UTF-16.
pub fn decode(charset: &str, bytes: &[u8]) -> Option<String> {
    match charset {
        "iso-8859-1" | "iso8859-1" | "iso_8859-1" | "latin1" | "latin-1" | "l1" | "us-ascii"
        | "ascii" | "windows-1252" | "cp1252" => Some(bytes.iter().copied().map(western).collect()),
        "utf-16" | "utf-16le" | "utf-16be" => Some(utf_16(bytes, charset == "utf-16be")),
        _ => None,
    }
}

fn western(byte: u8) -> char {
    match byte {
        0x80..=0x9f => WINDOWS_1252[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

fn utf_16(bytes: &[u8], is_big_endian: bool) -> String {
    let (is_big_endian, bytes) = match bytes {
        [0xfe, 0xff, rest @ ..] => (true, rest),
        [0xff, 0xfe, rest @ ..] => (false, rest),
        _ => (is_big_endian, bytes),
    };
    let units = bytes.as_chunks().0.iter().map(|&pair| {
        if is_big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_content_type_names_its_character_set() {
        for (content_type, charset) in [
            ("text/plain; charset=ISO-8859-1", Some("iso-8859-1")),
            (
                "text/csv;header=present; Charset=\"UTF-16\"",
                Some("utf-16"),
            ),
            ("application/json", None),
            ("text/plain; charset", None),
            ("", None),
        ] {
            assert_eq!(declared(content_type).as_deref(), charset, "{content_type}");
        }
    }

    #[test]
    fn older_character_sets_are_read() {
        for (charset, bytes, text) in [
            ("iso-8859-1", &b"caf\xe9"[..], "café"),
            ("windows-1252", b"\x80 5 \x96 \x9c", "€ 5 – œ"),
            ("utf-16", b"\xff\xfeh\0\xe9\0", "hé"),
            ("utf-16", b"\xfe\xff\0h\0\xe9", "hé"),
            ("utf-16be", b"\0h\xd8\x3e\xdd\xf6", "h🧶"),
            ("utf-16le", b"h\0\x3e\xd8", "h\u{fffd}"),
            ("utf-16le", b"h\0i", "h"),
        ] {
            assert_eq!(decode(charset, bytes).as_deref(), Some(text), "{charset}");
        }
        assert_eq!(decode("shift_jis", b"\x83\x8d"), None);
    }
}
