//! Text encodings used by 1-2-3 files.
//!
//! - **LMBCS** (Lotus Multi-Byte Character Set): Release 3 and later
//!   (.wk3, .wk4, .123). Bytes 0x20-0x7F are ASCII. A byte 0x01-0x1F is a
//!   "group" byte that selects a character set for the bytes after it.
//!   Bytes 0x80-0xFF with no group byte belong to group 1.
//! - **LICS** (Lotus International Character Set): Release 2 (.wk1).
//!   One byte per character.
//!
//! Tables come from the 1-2-3 9.8 disc (see `tools/gen_charsets.py`).

use crate::charset_tables::{LICS, LMBCS_GROUP1, LMBCS_GROUP2};

/// Which character set a file's text is stored in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    Lmbcs,
    Lics,
}

/// Decode text stored in `charset`. Stops at the first NUL.
pub fn decode(bytes: &[u8], charset: Charset) -> String {
    let bytes = bytes.split(|&c| c == 0).next().unwrap_or(&[]);
    match charset {
        Charset::Lmbcs => decode_lmbcs(bytes),
        Charset::Lics => bytes.iter().map(|&b| unit(LICS[b as usize])).collect(),
    }
}

/// Decode LMBCS text, the encoding of every file this crate reads except
/// .wk1. Kept as the default so callers without a file context work.
pub fn decode_text(bytes: &[u8]) -> String {
    decode(bytes, Charset::Lmbcs)
}

/// A character in one of the national LMBCS groups, by the code page each
/// stands for (the LMBCS layout, as in ICU's converter): one byte after
/// the group byte for 0x03-0x0B, two for the East Asian 0x10-0x13. 1-2-3
/// 9.8 writes @NUMBERSTRING's Japanese in group 0x10.
fn other_group(group: u8, rest: &[u8]) -> char {
    use encoding_rs::*;
    let enc = match group {
        0x03 => WINDOWS_1255,
        0x04 => WINDOWS_1256,
        0x05 => WINDOWS_1251,
        0x08 => WINDOWS_1254,
        0x0B => WINDOWS_874,
        0x10 => SHIFT_JIS,
        0x11 => EUC_KR,
        0x12 => BIG5,
        0x13 => GBK,
        _ => return char::REPLACEMENT_CHARACTER,
    };
    let (text, _, bad) = enc.decode(rest);
    let mut chars = text.chars();
    match (chars.next(), chars.next(), bad) {
        (Some(c), None, false) => c,
        _ => char::REPLACEMENT_CHARACTER,
    }
}

fn unit(u: u16) -> char {
    char::from_u32(u as u32).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// How many bytes an LMBCS character starting with `lead` takes, from
/// 1-2-3's "LMBCS Lead Byte Table" (ltscsn13.dll and main123w.dll).
fn lmbcs_width(lead: u8) -> usize {
    match lead {
        0x01..=0x0F | 0x18..=0x1F => 2,
        0x10..=0x17 => 3,
        _ => 1,
    }
}

fn decode_lmbcs(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let lead = b[i];
        let w = lmbcs_width(lead);
        let Some(rest) = b.get(i + 1..i + w) else {
            s.push(char::REPLACEMENT_CHARACTER);
            break;
        };
        s.push(match (lead, rest) {
            (0x20..=0x7F, _) => lead as char,
            (0x80..=0xFF, _) => unit(LMBCS_GROUP1[lead as usize]),
            (0x01, [c]) => unit(LMBCS_GROUP1[*c as usize]),
            (0x02, [c]) => unit(LMBCS_GROUP2[*c as usize]),
            // Group 0x14 is a big-endian UTF-16 code unit (LMBCS spec; the
            // lead-byte table gives it 3 bytes). Not yet seen in a sample.
            (0x14, [hi, lo]) => unit(u16::from_be_bytes([*hi, *lo])),
            (group, rest) => other_group(group, rest),
        });
        i += w;
    }
    s
}

/// Encode text as LMBCS, the character set of .wk3 and later files: ASCII
/// as is, group 1 (cp850) characters as one byte (>= 0x80) or `01 xx`,
/// group 2 as `02 xx`, anything else in the Basic Multilingual Plane as
/// group 0x14 (big-endian UTF-16); other characters become `?`.
pub fn encode_lmbcs(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        let u = ch as u32;
        if (0x20..0x80).contains(&u) {
            out.push(u as u8);
            continue;
        }
        let find =
            |t: &[u16; 256], from: usize| (from..256).find(|&i| t[i] as u32 == u && u != 0xFFFD);
        if let Some(i) = find(&LMBCS_GROUP1, 0x80) {
            out.push(i as u8);
        } else if let Some(i) = find(&LMBCS_GROUP1, 0x01) {
            out.extend_from_slice(&[0x01, i as u8]);
        } else if let Some(i) = find(&LMBCS_GROUP2, 0x01) {
            out.extend_from_slice(&[0x02, i as u8]);
        } else if let Ok(unit) = u16::try_from(u) {
            out.push(0x14);
            out.extend_from_slice(&unit.to_be_bytes());
        } else {
            out.push(b'?');
        }
    }
    out
}

/// Encode text as LICS, the character set of .wks/.wk1 files; characters
/// LICS lacks become `?`.
pub fn encode_lics(s: &str) -> Vec<u8> {
    s.chars()
        .map(|ch| {
            let u = ch as u32;
            if u < 0x80 {
                return u as u8;
            }
            (0x80..256)
                .find(|&i| LICS[i] as u32 == u)
                .map_or(b'?', |i| i as u8)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lmbcs_national_groups() {
        // What 1-2-3 9.8 saved for @NUMBERSTRING(123;1): Shift-JIS in group 0x10.
        let b = [
            0x10, 0x95, 0x53, 0x10, 0x93, 0xf1, 0x10, 0x8f, 0x5c, 0x10, 0x8e, 0x4f,
        ];
        assert_eq!(decode_text(&b), "百二十三");
        // Thai (cp874) and Cyrillic (cp1251).
        assert_eq!(decode_text(&[0x0B, 0xA1, 0x05, 0xC0]), "กА");
    }

    #[test]
    fn lmbcs_ascii_and_group_one() {
        // From shell.12m: `01 2B` is a left single quote.
        assert_eq!(
            decode(b"Remove the \x01+ to", Charset::Lmbcs),
            "Remove the \u{2018} to"
        );
        // A bare byte >= 0x80 is group 1 (cp850): 0x82 = é.
        assert_eq!(decode(b"caf\x82", Charset::Lmbcs), "café");
        // Group 1 below 0x80 holds typographic marks: 0x28 = ….
        assert_eq!(decode(b"\x01\x28", Charset::Lmbcs), "…");
    }

    #[test]
    fn lmbcs_greek_unicode_and_truncation() {
        assert_eq!(decode(b"\x02\x86", Charset::Lmbcs), "Ά");
        assert_eq!(decode(b"\x14\x20\xAC", Charset::Lmbcs), "€");
        assert_eq!(decode(b"ab\x01", Charset::Lmbcs), "ab\u{FFFD}");
        assert_eq!(decode(b"ab\0cd", Charset::Lmbcs), "ab");
    }

    #[test]
    fn encoders_round_trip() {
        for t in ["café", "Remove the \u{2018} to …", "Ά", "€", "Zürich"] {
            assert_eq!(decode(&encode_lmbcs(t), Charset::Lmbcs), t);
        }
        assert_eq!(encode_lmbcs("café"), b"caf\x82");
        assert_eq!(
            decode(&encode_lics("Œuvre œ Zürich"), Charset::Lics),
            "Œuvre œ Zürich"
        );
    }

    #[test]
    fn lics_accents_and_ligatures() {
        assert_eq!(decode(b"\xD7uvre \xF7", Charset::Lics), "Œuvre œ");
        assert_eq!(decode(b"\x80", Charset::Lics), "`");
        assert_eq!(decode(b"Z\xFCrich", Charset::Lics), "Zürich");
    }
}
