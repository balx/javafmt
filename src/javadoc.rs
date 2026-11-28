/*
 * Copyright 2016 Google Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License"); you may not use this file except
 * in compliance with the License. You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software distributed under the License
 * is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express
 * or implied. See the License for the specific language governing permissions and limitations under
 * the License.
 */

//! Javadoc formatting (port of com.google.googlejavaformat.java.javadoc).
//!
//! This is a port of google-java-format's `JavadocFormatter`, `JavadocLexer`, `JavadocWriter`,
//! `Token`, `NestingStack`, `CharStream` and `MarkdownPositions` (Copyright 2016 Google Inc. and
//! the google-java-format authors, Apache License 2.0). The commonmark-java parser that
//! `MarkdownPositions` relies on is replaced by a minimal hand-written port of the parts of
//! commonmark-java 0.29 that affect the computed positions (block structure, source spans and code
//! spans). Whenever the markdown contains a construct gjf rejects, or one this port is not sure
//! about, the input is returned unchanged.
//!
//! All string positions are byte offsets; all widths are Java `String.length()` (UTF-16 units).

use std::collections::{HashMap, VecDeque};

/// Port of `JavadocFormatter.formatJavadoc`. `input` starts with "/**" (classic) or "///"
/// (markdown). `block_indent` and `max_line_length` are in Java chars (UTF-16 code units).
pub fn format_javadoc(input: &str, block_indent: usize, max_line_length: usize) -> String {
    let classic = if input.starts_with("/**") {
        true
    } else if input.starts_with("///") {
        false
    } else {
        // Java throws IllegalArgumentException; callers never pass such input.
        return input.to_string();
    };
    let text = if classic {
        classic_comment_text(input)
    } else {
        markdown_comment_text(input)
    };
    let Some(text) = text else {
        return input.to_string();
    };
    let Ok(tokens) = lex(&text, classic) else {
        return input.to_string();
    };
    let result = render(tokens, block_indent, classic, max_line_length);
    if classic {
        make_single_line_if_possible(block_indent, result, max_line_length)
    } else {
        result
    }
}

// ---------------------------------------------------------------------------------------------
// Java string helpers

/// Java `String.length()`.
fn jlen(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}

/// Byte offset of the given UTF-16 offset (clamped to the string length).
fn byte_index(s: &str, utf16: usize) -> usize {
    if s.is_ascii() {
        return utf16.min(s.len());
    }
    let mut u = 0;
    for (i, c) in s.char_indices() {
        if u >= utf16 {
            return i;
        }
        u += c.len_utf16();
    }
    s.len()
}

/// Java `String.trim()`.
fn jtrim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// Java `String.lines()`: splits on `\n`, `\r` and `\r\n`, without a trailing empty line.
fn java_lines(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'\n' => {
                out.push(&s[start..i]);
                i += 1;
                start = i;
            }
            b'\r' => {
                out.push(&s[start..i]);
                i += 1;
                if i < b.len() && b[i] == b'\n' {
                    i += 1;
                }
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < b.len() {
        out.push(&s[start..]);
    }
    out
}

/// Java regex `\s` (without UNICODE_CHARACTER_CLASS).
fn is_jspace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

/// Characters that Java regex `.` does not match (without DOTALL).
fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Java regex `\w`.
fn is_w(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Java `Character.isLetterOrDigit` (on a code point).
fn is_letter_or_digit(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric();
    }
    let c = c as u32;
    // Index of the first range end >= c; c is inside if that range starts <= c.
    let i = LETTER_OR_DIGIT_RANGES.partition_point(|&(_, end)| end < c);
    LETTER_OR_DIGIT_RANGES
        .get(i)
        .is_some_and(|&(start, _)| start <= c)
}

/// Inclusive non-ASCII code point ranges for which `Character.isLetterOrDigit` is true, generated
/// with JDK 25 (Unicode 16) by iterating `Character.isLetterOrDigit(int)` over all code points.
#[rustfmt::skip]
const LETTER_OR_DIGIT_RANGES: &[(u32, u32)] = &[
    (0xAA, 0xAA), (0xB5, 0xB5), (0xBA, 0xBA), (0xC0, 0xD6), (0xD8, 0xF6), (0xF8, 0x2C1),
    (0x2C6, 0x2D1), (0x2E0, 0x2E4), (0x2EC, 0x2EC), (0x2EE, 0x2EE), (0x370, 0x374), (0x376, 0x377),
    (0x37A, 0x37D), (0x37F, 0x37F), (0x386, 0x386), (0x388, 0x38A), (0x38C, 0x38C), (0x38E, 0x3A1),
    (0x3A3, 0x3F5), (0x3F7, 0x481), (0x48A, 0x52F), (0x531, 0x556), (0x559, 0x559), (0x560, 0x588),
    (0x5D0, 0x5EA), (0x5EF, 0x5F2), (0x620, 0x64A), (0x660, 0x669), (0x66E, 0x66F), (0x671, 0x6D3),
    (0x6D5, 0x6D5), (0x6E5, 0x6E6), (0x6EE, 0x6FC), (0x6FF, 0x6FF), (0x710, 0x710), (0x712, 0x72F),
    (0x74D, 0x7A5), (0x7B1, 0x7B1), (0x7C0, 0x7EA), (0x7F4, 0x7F5), (0x7FA, 0x7FA), (0x800, 0x815),
    (0x81A, 0x81A), (0x824, 0x824), (0x828, 0x828), (0x840, 0x858), (0x860, 0x86A), (0x870, 0x887),
    (0x889, 0x88E), (0x8A0, 0x8C9), (0x904, 0x939), (0x93D, 0x93D), (0x950, 0x950), (0x958, 0x961),
    (0x966, 0x96F), (0x971, 0x980), (0x985, 0x98C), (0x98F, 0x990), (0x993, 0x9A8), (0x9AA, 0x9B0),
    (0x9B2, 0x9B2), (0x9B6, 0x9B9), (0x9BD, 0x9BD), (0x9CE, 0x9CE), (0x9DC, 0x9DD), (0x9DF, 0x9E1),
    (0x9E6, 0x9F1), (0x9FC, 0x9FC), (0xA05, 0xA0A), (0xA0F, 0xA10), (0xA13, 0xA28), (0xA2A, 0xA30),
    (0xA32, 0xA33), (0xA35, 0xA36), (0xA38, 0xA39), (0xA59, 0xA5C), (0xA5E, 0xA5E), (0xA66, 0xA6F),
    (0xA72, 0xA74), (0xA85, 0xA8D), (0xA8F, 0xA91), (0xA93, 0xAA8), (0xAAA, 0xAB0), (0xAB2, 0xAB3),
    (0xAB5, 0xAB9), (0xABD, 0xABD), (0xAD0, 0xAD0), (0xAE0, 0xAE1), (0xAE6, 0xAEF), (0xAF9, 0xAF9),
    (0xB05, 0xB0C), (0xB0F, 0xB10), (0xB13, 0xB28), (0xB2A, 0xB30), (0xB32, 0xB33), (0xB35, 0xB39),
    (0xB3D, 0xB3D), (0xB5C, 0xB5D), (0xB5F, 0xB61), (0xB66, 0xB6F), (0xB71, 0xB71), (0xB83, 0xB83),
    (0xB85, 0xB8A), (0xB8E, 0xB90), (0xB92, 0xB95), (0xB99, 0xB9A), (0xB9C, 0xB9C), (0xB9E, 0xB9F),
    (0xBA3, 0xBA4), (0xBA8, 0xBAA), (0xBAE, 0xBB9), (0xBD0, 0xBD0), (0xBE6, 0xBEF), (0xC05, 0xC0C),
    (0xC0E, 0xC10), (0xC12, 0xC28), (0xC2A, 0xC39), (0xC3D, 0xC3D), (0xC58, 0xC5A), (0xC5D, 0xC5D),
    (0xC60, 0xC61), (0xC66, 0xC6F), (0xC80, 0xC80), (0xC85, 0xC8C), (0xC8E, 0xC90), (0xC92, 0xCA8),
    (0xCAA, 0xCB3), (0xCB5, 0xCB9), (0xCBD, 0xCBD), (0xCDD, 0xCDE), (0xCE0, 0xCE1), (0xCE6, 0xCEF),
    (0xCF1, 0xCF2), (0xD04, 0xD0C), (0xD0E, 0xD10), (0xD12, 0xD3A), (0xD3D, 0xD3D), (0xD4E, 0xD4E),
    (0xD54, 0xD56), (0xD5F, 0xD61), (0xD66, 0xD6F), (0xD7A, 0xD7F), (0xD85, 0xD96), (0xD9A, 0xDB1),
    (0xDB3, 0xDBB), (0xDBD, 0xDBD), (0xDC0, 0xDC6), (0xDE6, 0xDEF), (0xE01, 0xE30), (0xE32, 0xE33),
    (0xE40, 0xE46), (0xE50, 0xE59), (0xE81, 0xE82), (0xE84, 0xE84), (0xE86, 0xE8A), (0xE8C, 0xEA3),
    (0xEA5, 0xEA5), (0xEA7, 0xEB0), (0xEB2, 0xEB3), (0xEBD, 0xEBD), (0xEC0, 0xEC4), (0xEC6, 0xEC6),
    (0xED0, 0xED9), (0xEDC, 0xEDF), (0xF00, 0xF00), (0xF20, 0xF29), (0xF40, 0xF47), (0xF49, 0xF6C),
    (0xF88, 0xF8C), (0x1000, 0x102A), (0x103F, 0x1049), (0x1050, 0x1055), (0x105A, 0x105D), (0x1061, 0x1061),
    (0x1065, 0x1066), (0x106E, 0x1070), (0x1075, 0x1081), (0x108E, 0x108E), (0x1090, 0x1099), (0x10A0, 0x10C5),
    (0x10C7, 0x10C7), (0x10CD, 0x10CD), (0x10D0, 0x10FA), (0x10FC, 0x1248), (0x124A, 0x124D), (0x1250, 0x1256),
    (0x1258, 0x1258), (0x125A, 0x125D), (0x1260, 0x1288), (0x128A, 0x128D), (0x1290, 0x12B0), (0x12B2, 0x12B5),
    (0x12B8, 0x12BE), (0x12C0, 0x12C0), (0x12C2, 0x12C5), (0x12C8, 0x12D6), (0x12D8, 0x1310), (0x1312, 0x1315),
    (0x1318, 0x135A), (0x1380, 0x138F), (0x13A0, 0x13F5), (0x13F8, 0x13FD), (0x1401, 0x166C), (0x166F, 0x167F),
    (0x1681, 0x169A), (0x16A0, 0x16EA), (0x16F1, 0x16F8), (0x1700, 0x1711), (0x171F, 0x1731), (0x1740, 0x1751),
    (0x1760, 0x176C), (0x176E, 0x1770), (0x1780, 0x17B3), (0x17D7, 0x17D7), (0x17DC, 0x17DC), (0x17E0, 0x17E9),
    (0x1810, 0x1819), (0x1820, 0x1878), (0x1880, 0x1884), (0x1887, 0x18A8), (0x18AA, 0x18AA), (0x18B0, 0x18F5),
    (0x1900, 0x191E), (0x1946, 0x196D), (0x1970, 0x1974), (0x1980, 0x19AB), (0x19B0, 0x19C9), (0x19D0, 0x19D9),
    (0x1A00, 0x1A16), (0x1A20, 0x1A54), (0x1A80, 0x1A89), (0x1A90, 0x1A99), (0x1AA7, 0x1AA7), (0x1B05, 0x1B33),
    (0x1B45, 0x1B4C), (0x1B50, 0x1B59), (0x1B83, 0x1BA0), (0x1BAE, 0x1BE5), (0x1C00, 0x1C23), (0x1C40, 0x1C49),
    (0x1C4D, 0x1C7D), (0x1C80, 0x1C8A), (0x1C90, 0x1CBA), (0x1CBD, 0x1CBF), (0x1CE9, 0x1CEC), (0x1CEE, 0x1CF3),
    (0x1CF5, 0x1CF6), (0x1CFA, 0x1CFA), (0x1D00, 0x1DBF), (0x1E00, 0x1F15), (0x1F18, 0x1F1D), (0x1F20, 0x1F45),
    (0x1F48, 0x1F4D), (0x1F50, 0x1F57), (0x1F59, 0x1F59), (0x1F5B, 0x1F5B), (0x1F5D, 0x1F5D), (0x1F5F, 0x1F7D),
    (0x1F80, 0x1FB4), (0x1FB6, 0x1FBC), (0x1FBE, 0x1FBE), (0x1FC2, 0x1FC4), (0x1FC6, 0x1FCC), (0x1FD0, 0x1FD3),
    (0x1FD6, 0x1FDB), (0x1FE0, 0x1FEC), (0x1FF2, 0x1FF4), (0x1FF6, 0x1FFC), (0x2071, 0x2071), (0x207F, 0x207F),
    (0x2090, 0x209C), (0x2102, 0x2102), (0x2107, 0x2107), (0x210A, 0x2113), (0x2115, 0x2115), (0x2119, 0x211D),
    (0x2124, 0x2124), (0x2126, 0x2126), (0x2128, 0x2128), (0x212A, 0x212D), (0x212F, 0x2139), (0x213C, 0x213F),
    (0x2145, 0x2149), (0x214E, 0x214E), (0x2183, 0x2184), (0x2C00, 0x2CE4), (0x2CEB, 0x2CEE), (0x2CF2, 0x2CF3),
    (0x2D00, 0x2D25), (0x2D27, 0x2D27), (0x2D2D, 0x2D2D), (0x2D30, 0x2D67), (0x2D6F, 0x2D6F), (0x2D80, 0x2D96),
    (0x2DA0, 0x2DA6), (0x2DA8, 0x2DAE), (0x2DB0, 0x2DB6), (0x2DB8, 0x2DBE), (0x2DC0, 0x2DC6), (0x2DC8, 0x2DCE),
    (0x2DD0, 0x2DD6), (0x2DD8, 0x2DDE), (0x2E2F, 0x2E2F), (0x3005, 0x3006), (0x3031, 0x3035), (0x303B, 0x303C),
    (0x3041, 0x3096), (0x309D, 0x309F), (0x30A1, 0x30FA), (0x30FC, 0x30FF), (0x3105, 0x312F), (0x3131, 0x318E),
    (0x31A0, 0x31BF), (0x31F0, 0x31FF), (0x3400, 0x4DBF), (0x4E00, 0xA48C), (0xA4D0, 0xA4FD), (0xA500, 0xA60C),
    (0xA610, 0xA62B), (0xA640, 0xA66E), (0xA67F, 0xA69D), (0xA6A0, 0xA6E5), (0xA717, 0xA71F), (0xA722, 0xA788),
    (0xA78B, 0xA7CD), (0xA7D0, 0xA7D1), (0xA7D3, 0xA7D3), (0xA7D5, 0xA7DC), (0xA7F2, 0xA801), (0xA803, 0xA805),
    (0xA807, 0xA80A), (0xA80C, 0xA822), (0xA840, 0xA873), (0xA882, 0xA8B3), (0xA8D0, 0xA8D9), (0xA8F2, 0xA8F7),
    (0xA8FB, 0xA8FB), (0xA8FD, 0xA8FE), (0xA900, 0xA925), (0xA930, 0xA946), (0xA960, 0xA97C), (0xA984, 0xA9B2),
    (0xA9CF, 0xA9D9), (0xA9E0, 0xA9E4), (0xA9E6, 0xA9FE), (0xAA00, 0xAA28), (0xAA40, 0xAA42), (0xAA44, 0xAA4B),
    (0xAA50, 0xAA59), (0xAA60, 0xAA76), (0xAA7A, 0xAA7A), (0xAA7E, 0xAAAF), (0xAAB1, 0xAAB1), (0xAAB5, 0xAAB6),
    (0xAAB9, 0xAABD), (0xAAC0, 0xAAC0), (0xAAC2, 0xAAC2), (0xAADB, 0xAADD), (0xAAE0, 0xAAEA), (0xAAF2, 0xAAF4),
    (0xAB01, 0xAB06), (0xAB09, 0xAB0E), (0xAB11, 0xAB16), (0xAB20, 0xAB26), (0xAB28, 0xAB2E), (0xAB30, 0xAB5A),
    (0xAB5C, 0xAB69), (0xAB70, 0xABE2), (0xABF0, 0xABF9), (0xAC00, 0xD7A3), (0xD7B0, 0xD7C6), (0xD7CB, 0xD7FB),
    (0xF900, 0xFA6D), (0xFA70, 0xFAD9), (0xFB00, 0xFB06), (0xFB13, 0xFB17), (0xFB1D, 0xFB1D), (0xFB1F, 0xFB28),
    (0xFB2A, 0xFB36), (0xFB38, 0xFB3C), (0xFB3E, 0xFB3E), (0xFB40, 0xFB41), (0xFB43, 0xFB44), (0xFB46, 0xFBB1),
    (0xFBD3, 0xFD3D), (0xFD50, 0xFD8F), (0xFD92, 0xFDC7), (0xFDF0, 0xFDFB), (0xFE70, 0xFE74), (0xFE76, 0xFEFC),
    (0xFF10, 0xFF19), (0xFF21, 0xFF3A), (0xFF41, 0xFF5A), (0xFF66, 0xFFBE), (0xFFC2, 0xFFC7), (0xFFCA, 0xFFCF),
    (0xFFD2, 0xFFD7), (0xFFDA, 0xFFDC), (0x10000, 0x1000B), (0x1000D, 0x10026), (0x10028, 0x1003A), (0x1003C, 0x1003D),
    (0x1003F, 0x1004D), (0x10050, 0x1005D), (0x10080, 0x100FA), (0x10280, 0x1029C), (0x102A0, 0x102D0), (0x10300, 0x1031F),
    (0x1032D, 0x10340), (0x10342, 0x10349), (0x10350, 0x10375), (0x10380, 0x1039D), (0x103A0, 0x103C3), (0x103C8, 0x103CF),
    (0x10400, 0x1049D), (0x104A0, 0x104A9), (0x104B0, 0x104D3), (0x104D8, 0x104FB), (0x10500, 0x10527), (0x10530, 0x10563),
    (0x10570, 0x1057A), (0x1057C, 0x1058A), (0x1058C, 0x10592), (0x10594, 0x10595), (0x10597, 0x105A1), (0x105A3, 0x105B1),
    (0x105B3, 0x105B9), (0x105BB, 0x105BC), (0x105C0, 0x105F3), (0x10600, 0x10736), (0x10740, 0x10755), (0x10760, 0x10767),
    (0x10780, 0x10785), (0x10787, 0x107B0), (0x107B2, 0x107BA), (0x10800, 0x10805), (0x10808, 0x10808), (0x1080A, 0x10835),
    (0x10837, 0x10838), (0x1083C, 0x1083C), (0x1083F, 0x10855), (0x10860, 0x10876), (0x10880, 0x1089E), (0x108E0, 0x108F2),
    (0x108F4, 0x108F5), (0x10900, 0x10915), (0x10920, 0x10939), (0x10980, 0x109B7), (0x109BE, 0x109BF), (0x10A00, 0x10A00),
    (0x10A10, 0x10A13), (0x10A15, 0x10A17), (0x10A19, 0x10A35), (0x10A60, 0x10A7C), (0x10A80, 0x10A9C), (0x10AC0, 0x10AC7),
    (0x10AC9, 0x10AE4), (0x10B00, 0x10B35), (0x10B40, 0x10B55), (0x10B60, 0x10B72), (0x10B80, 0x10B91), (0x10C00, 0x10C48),
    (0x10C80, 0x10CB2), (0x10CC0, 0x10CF2), (0x10D00, 0x10D23), (0x10D30, 0x10D39), (0x10D40, 0x10D65), (0x10D6F, 0x10D85),
    (0x10E80, 0x10EA9), (0x10EB0, 0x10EB1), (0x10EC2, 0x10EC4), (0x10F00, 0x10F1C), (0x10F27, 0x10F27), (0x10F30, 0x10F45),
    (0x10F70, 0x10F81), (0x10FB0, 0x10FC4), (0x10FE0, 0x10FF6), (0x11003, 0x11037), (0x11066, 0x1106F), (0x11071, 0x11072),
    (0x11075, 0x11075), (0x11083, 0x110AF), (0x110D0, 0x110E8), (0x110F0, 0x110F9), (0x11103, 0x11126), (0x11136, 0x1113F),
    (0x11144, 0x11144), (0x11147, 0x11147), (0x11150, 0x11172), (0x11176, 0x11176), (0x11183, 0x111B2), (0x111C1, 0x111C4),
    (0x111D0, 0x111DA), (0x111DC, 0x111DC), (0x11200, 0x11211), (0x11213, 0x1122B), (0x1123F, 0x11240), (0x11280, 0x11286),
    (0x11288, 0x11288), (0x1128A, 0x1128D), (0x1128F, 0x1129D), (0x1129F, 0x112A8), (0x112B0, 0x112DE), (0x112F0, 0x112F9),
    (0x11305, 0x1130C), (0x1130F, 0x11310), (0x11313, 0x11328), (0x1132A, 0x11330), (0x11332, 0x11333), (0x11335, 0x11339),
    (0x1133D, 0x1133D), (0x11350, 0x11350), (0x1135D, 0x11361), (0x11380, 0x11389), (0x1138B, 0x1138B), (0x1138E, 0x1138E),
    (0x11390, 0x113B5), (0x113B7, 0x113B7), (0x113D1, 0x113D1), (0x113D3, 0x113D3), (0x11400, 0x11434), (0x11447, 0x1144A),
    (0x11450, 0x11459), (0x1145F, 0x11461), (0x11480, 0x114AF), (0x114C4, 0x114C5), (0x114C7, 0x114C7), (0x114D0, 0x114D9),
    (0x11580, 0x115AE), (0x115D8, 0x115DB), (0x11600, 0x1162F), (0x11644, 0x11644), (0x11650, 0x11659), (0x11680, 0x116AA),
    (0x116B8, 0x116B8), (0x116C0, 0x116C9), (0x116D0, 0x116E3), (0x11700, 0x1171A), (0x11730, 0x11739), (0x11740, 0x11746),
    (0x11800, 0x1182B), (0x118A0, 0x118E9), (0x118FF, 0x11906), (0x11909, 0x11909), (0x1190C, 0x11913), (0x11915, 0x11916),
    (0x11918, 0x1192F), (0x1193F, 0x1193F), (0x11941, 0x11941), (0x11950, 0x11959), (0x119A0, 0x119A7), (0x119AA, 0x119D0),
    (0x119E1, 0x119E1), (0x119E3, 0x119E3), (0x11A00, 0x11A00), (0x11A0B, 0x11A32), (0x11A3A, 0x11A3A), (0x11A50, 0x11A50),
    (0x11A5C, 0x11A89), (0x11A9D, 0x11A9D), (0x11AB0, 0x11AF8), (0x11BC0, 0x11BE0), (0x11BF0, 0x11BF9), (0x11C00, 0x11C08),
    (0x11C0A, 0x11C2E), (0x11C40, 0x11C40), (0x11C50, 0x11C59), (0x11C72, 0x11C8F), (0x11D00, 0x11D06), (0x11D08, 0x11D09),
    (0x11D0B, 0x11D30), (0x11D46, 0x11D46), (0x11D50, 0x11D59), (0x11D60, 0x11D65), (0x11D67, 0x11D68), (0x11D6A, 0x11D89),
    (0x11D98, 0x11D98), (0x11DA0, 0x11DA9), (0x11EE0, 0x11EF2), (0x11F02, 0x11F02), (0x11F04, 0x11F10), (0x11F12, 0x11F33),
    (0x11F50, 0x11F59), (0x11FB0, 0x11FB0), (0x12000, 0x12399), (0x12480, 0x12543), (0x12F90, 0x12FF0), (0x13000, 0x1342F),
    (0x13441, 0x13446), (0x13460, 0x143FA), (0x14400, 0x14646), (0x16100, 0x1611D), (0x16130, 0x16139), (0x16800, 0x16A38),
    (0x16A40, 0x16A5E), (0x16A60, 0x16A69), (0x16A70, 0x16ABE), (0x16AC0, 0x16AC9), (0x16AD0, 0x16AED), (0x16B00, 0x16B2F),
    (0x16B40, 0x16B43), (0x16B50, 0x16B59), (0x16B63, 0x16B77), (0x16B7D, 0x16B8F), (0x16D40, 0x16D6C), (0x16D70, 0x16D79),
    (0x16E40, 0x16E7F), (0x16F00, 0x16F4A), (0x16F50, 0x16F50), (0x16F93, 0x16F9F), (0x16FE0, 0x16FE1), (0x16FE3, 0x16FE3),
    (0x17000, 0x187F7), (0x18800, 0x18CD5), (0x18CFF, 0x18D08), (0x1AFF0, 0x1AFF3), (0x1AFF5, 0x1AFFB), (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B122), (0x1B132, 0x1B132), (0x1B150, 0x1B152), (0x1B155, 0x1B155), (0x1B164, 0x1B167), (0x1B170, 0x1B2FB),
    (0x1BC00, 0x1BC6A), (0x1BC70, 0x1BC7C), (0x1BC80, 0x1BC88), (0x1BC90, 0x1BC99), (0x1CCF0, 0x1CCF9), (0x1D400, 0x1D454),
    (0x1D456, 0x1D49C), (0x1D49E, 0x1D49F), (0x1D4A2, 0x1D4A2), (0x1D4A5, 0x1D4A6), (0x1D4A9, 0x1D4AC), (0x1D4AE, 0x1D4B9),
    (0x1D4BB, 0x1D4BB), (0x1D4BD, 0x1D4C3), (0x1D4C5, 0x1D505), (0x1D507, 0x1D50A), (0x1D50D, 0x1D514), (0x1D516, 0x1D51C),
    (0x1D51E, 0x1D539), (0x1D53B, 0x1D53E), (0x1D540, 0x1D544), (0x1D546, 0x1D546), (0x1D54A, 0x1D550), (0x1D552, 0x1D6A5),
    (0x1D6A8, 0x1D6C0), (0x1D6C2, 0x1D6DA), (0x1D6DC, 0x1D6FA), (0x1D6FC, 0x1D714), (0x1D716, 0x1D734), (0x1D736, 0x1D74E),
    (0x1D750, 0x1D76E), (0x1D770, 0x1D788), (0x1D78A, 0x1D7A8), (0x1D7AA, 0x1D7C2), (0x1D7C4, 0x1D7CB), (0x1D7CE, 0x1D7FF),
    (0x1DF00, 0x1DF1E), (0x1DF25, 0x1DF2A), (0x1E030, 0x1E06D), (0x1E100, 0x1E12C), (0x1E137, 0x1E13D), (0x1E140, 0x1E149),
    (0x1E14E, 0x1E14E), (0x1E290, 0x1E2AD), (0x1E2C0, 0x1E2EB), (0x1E2F0, 0x1E2F9), (0x1E4D0, 0x1E4EB), (0x1E4F0, 0x1E4F9),
    (0x1E5D0, 0x1E5ED), (0x1E5F0, 0x1E5FA), (0x1E7E0, 0x1E7E6), (0x1E7E8, 0x1E7EB), (0x1E7ED, 0x1E7EE), (0x1E7F0, 0x1E7FE),
    (0x1E800, 0x1E8C4), (0x1E900, 0x1E943), (0x1E94B, 0x1E94B), (0x1E950, 0x1E959), (0x1EE00, 0x1EE03), (0x1EE05, 0x1EE1F),
    (0x1EE21, 0x1EE22), (0x1EE24, 0x1EE24), (0x1EE27, 0x1EE27), (0x1EE29, 0x1EE32), (0x1EE34, 0x1EE37), (0x1EE39, 0x1EE39),
    (0x1EE3B, 0x1EE3B), (0x1EE42, 0x1EE42), (0x1EE47, 0x1EE47), (0x1EE49, 0x1EE49), (0x1EE4B, 0x1EE4B), (0x1EE4D, 0x1EE4F),
    (0x1EE51, 0x1EE52), (0x1EE54, 0x1EE54), (0x1EE57, 0x1EE57), (0x1EE59, 0x1EE59), (0x1EE5B, 0x1EE5B), (0x1EE5D, 0x1EE5D),
    (0x1EE5F, 0x1EE5F), (0x1EE61, 0x1EE62), (0x1EE64, 0x1EE64), (0x1EE67, 0x1EE6A), (0x1EE6C, 0x1EE72), (0x1EE74, 0x1EE77),
    (0x1EE79, 0x1EE7C), (0x1EE7E, 0x1EE7E), (0x1EE80, 0x1EE89), (0x1EE8B, 0x1EE9B), (0x1EEA1, 0x1EEA3), (0x1EEA5, 0x1EEA9),
    (0x1EEAB, 0x1EEBB), (0x1FBF0, 0x1FBF9), (0x20000, 0x2A6DF), (0x2A700, 0x2B739), (0x2B740, 0x2B81D), (0x2B820, 0x2CEA1),
    (0x2CEB0, 0x2EBE0), (0x2EBF0, 0x2EE5D), (0x2F800, 0x2FA1D), (0x30000, 0x3134A), (0x31350, 0x323AF),
];

/// Java `Pattern` word character for `\b`.
fn is_java_word(c: char) -> bool {
    c == '_' || is_letter_or_digit(c)
}

/// `isWordChar` on a Java `char`: supplementary characters are surrogates, never letters.
fn is_word_char_utf16(c: char) -> bool {
    (c as u32) <= 0xFFFF && (c == '_' || is_letter_or_digit(c))
}

fn first_index_not_space_tab(s: &str) -> Option<usize> {
    s.bytes().position(|b| b != b' ' && b != b'\t')
}

// ---------------------------------------------------------------------------------------------
// JavadocFormatter

fn strip_javadoc_begin_and_end(input: &str) -> Option<&str> {
    if !input.ends_with("*/") || input.len() <= 4 {
        return None;
    }
    let b = input.as_bytes();
    let mut end = input.len() - 2;
    while end > 3 && b[end - 1] == b'*' {
        end -= 1;
    }
    Some(&input[3..end])
}

/// `^[ \t]*[*][ \t]?`; returns the match end.
fn classic_prefix(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i < b.len() && b[i] == b'*' {
        i += 1;
        if i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        Some(i)
    } else {
        None
    }
}

fn classic_comment_text(input: &str) -> Option<String> {
    let stripped = strip_javadoc_begin_and_end(input)?;
    let lines = java_lines(stripped);
    if lines.is_empty() {
        return Some(String::new());
    }
    let mut processed: Vec<&str> = vec![lines[0]];
    let continuations = &lines[1..];
    let star_prefix_length = continuations
        .iter()
        .filter_map(|l| classic_prefix(l))
        .min()
        .unwrap_or(0);
    let non_star_min_leading = continuations
        .iter()
        .filter(|l| classic_prefix(l).is_none())
        .filter_map(|l| first_index_not_space_tab(l))
        .min()
        .unwrap_or(0);
    let strip = star_prefix_length.min(non_star_min_leading);
    for line in continuations {
        if let Some(end) = classic_prefix(line) {
            processed.push(&line[end..]);
        } else if jlen(line) >= strip {
            processed.push(&line[byte_index(line, strip)..]);
        } else {
            processed.push("");
        }
    }
    Some(strip_common_leading_whitespace(&processed))
}

fn markdown_comment_text(input: &str) -> Option<String> {
    let mut lines = Vec::new();
    for line in java_lines(input) {
        let i = line.find("///")?;
        lines.push(&line[i + 3..]);
    }
    Some(strip_common_leading_whitespace(&lines))
}

fn strip_common_leading_whitespace(lines: &[&str]) -> String {
    let leading = lines
        .iter()
        .filter_map(|l| first_index_not_space_tab(l))
        .min()
        .unwrap_or(0);
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if jlen(line) >= leading {
            out.push_str(&line[byte_index(line, leading)..]);
        }
    }
    out
}

/// `^<\w+\s*/?\s*>` (case-insensitive), as a full match.
fn is_simple_tag(s: &str) -> bool {
    let b = s.as_bytes();
    if b.first() != Some(&b'<') {
        return false;
    }
    let mut i = 1;
    let start = i;
    while i < b.len() && is_w(b[i]) {
        i += 1;
    }
    if i == start {
        return false;
    }
    while i < b.len() && is_jspace(b[i] as char) {
        i += 1;
    }
    if i < b.len() && b[i] == b'/' {
        i += 1;
    }
    while i < b.len() && is_jspace(b[i] as char) {
        i += 1;
    }
    i + 1 == b.len() && b[i] == b'>'
}

/// Matches ` */[*][*]\n *[*] (.*)\n *[*]/` and returns group 1.
fn one_content_line(s: &str) -> Option<&str> {
    let t = s.trim_start_matches(' ').strip_prefix("/**\n")?;
    let t = t.trim_start_matches(' ').strip_prefix("* ")?;
    let end = t.find(is_line_terminator).unwrap_or(t.len());
    let (group, rest) = t.split_at(end);
    let rest = rest.strip_prefix('\n')?;
    (rest.trim_start_matches(' ') == "*/").then_some(group)
}

fn make_single_line_if_possible(block_indent: usize, input: String, max: usize) -> String {
    if let Some(line) = one_content_line(&input) {
        if line.is_empty() {
            return "/** */".to_string();
        }
        let content_length = max as i64 - 7 - block_indent as i64;
        let fits = jlen(line) as i64 <= content_length;
        if fits && !(line.starts_with('@') && line != "@hide") {
            return format!("/** {line} */");
        }
    }
    input
}

fn render(tokens: Vec<Token>, block_indent: usize, classic: bool, max: usize) -> String {
    let mut w = Writer::new(block_indent, classic, max);
    for t in tokens {
        match t.k {
            K::BeginJavadoc => w.write_begin_javadoc(),
            K::EndJavadoc => {
                w.write_end_javadoc();
                return w.out;
            }
            K::FooterTag => w.write_footer_javadoc_tag_start(&t.v),
            K::SnippetBegin => {
                w.request_blank_line();
                w.write_token(t.k, &t.v);
            }
            K::SnippetEnd => {
                w.write_token(t.k, &t.v);
                w.request_blank_line();
            }
            K::ListOpen => w.write_list_open(&t.v),
            K::ListClose => w.write_list_close(&t.v),
            K::ListItemOpen => w.write_list_item_open(&t.v),
            K::HeaderOpen | K::TableOpen | K::PreOpen => {
                w.request_blank_line();
                w.write_token(t.k, &t.v);
            }
            K::HeaderClose | K::TableClose | K::PreClose => {
                w.write_token(t.k, &t.v);
                w.request_blank_line();
            }
            K::ParagraphOpen => {
                let v = if is_simple_tag(&t.v) { "<p>" } else { &t.v };
                w.write_paragraph_open(v);
            }
            K::BlockQuoteOpen => {
                w.request_blank_line();
                w.write_token(t.k, &t.v);
                w.request_newline();
            }
            K::BlockQuoteClose => {
                w.request_newline();
                w.write_token(t.k, &t.v);
                w.request_blank_line();
            }
            K::MdBlockQuoteOpen => {
                if !w.at_start_of_line {
                    w.request_newline();
                }
                w.write_token(K::MdBlockQuoteOpen, "> ");
                w.indent_stack.push(Indent::BlockQuote);
            }
            K::MdBlockQuoteClose => w.pop_indent_until(|i| matches!(i, Indent::BlockQuote)),
            K::CodeOpen | K::CodeClose | K::Literal => w.write_token(t.k, &t.v),
            K::MoeBegin => w.requested_moe_begin = Some(t.v),
            K::MoeEnd => w.write_moe_end_strip_comment(&t.v),
            K::HtmlComment => w.write_html_comment(&t.v),
            K::Br => {
                let v = if is_simple_tag(&t.v) { "<br>" } else { &t.v };
                w.write_token(K::Br, v);
                w.request_newline();
            }
            K::Whitespace => {
                if !classic && has_multiple_newlines(&t.v) {
                    w.request_blank_line();
                } else {
                    w.request_whitespace(Ws::Whitespace);
                }
            }
            K::ForcedNewline => w.write_newline(false),
            K::MdHardLineBreak => {
                w.write_token(K::Literal, "\\");
                w.write_newline(true);
            }
            K::MdFencedCode => w.write_markdown_fenced_code_block(&t),
            K::MdTable => w.write_markdown_table(&t.v),
            K::ListItemClose
            | K::OptionalLineBreak
            | K::ParagraphClose
            | K::MdCodeSpanStart
            | K::MdCodeSpanEnd
            | K::BlockQuoteMarker => {}
        }
    }
    unreachable!("token stream without EndJavadoc")
}

// ---------------------------------------------------------------------------------------------
// Token

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum K {
    BeginJavadoc,
    EndJavadoc,
    FooterTag,
    SnippetBegin,
    SnippetEnd,
    ListOpen,
    ListClose,
    ListItemOpen,
    ListItemClose,
    HeaderOpen,
    HeaderClose,
    ParagraphOpen,
    ParagraphClose,
    BlockQuoteOpen,
    BlockQuoteClose,
    MdBlockQuoteOpen,
    MdBlockQuoteClose,
    PreOpen,
    PreClose,
    CodeOpen,
    CodeClose,
    TableOpen,
    TableClose,
    MoeBegin,
    MoeEnd,
    HtmlComment,
    Br,
    MdCodeSpanStart,
    MdCodeSpanEnd,
    MdFencedCode,
    MdTable,
    Whitespace,
    ForcedNewline,
    MdHardLineBreak,
    OptionalLineBreak,
    BlockQuoteMarker,
    Literal,
}

impl K {
    fn is_start_of_line(self) -> bool {
        matches!(
            self,
            K::ListItemOpen
                | K::HeaderOpen
                | K::ParagraphOpen
                | K::BlockQuoteOpen
                | K::MdBlockQuoteOpen
        )
    }
}

#[derive(Clone, Debug)]
struct Token {
    k: K,
    v: String,
    fence: Option<Box<Fence>>,
}

#[derive(Clone, Debug)]
struct Fence {
    start: String,
    end: String,
    literal: String,
}

impl Token {
    fn new(k: K, v: impl Into<String>) -> Token {
        Token {
            k,
            v: v.into(),
            fence: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// JavadocLexer

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ctx {
    HtmlPre,
    HtmlCode,
    MarkdownCode,
    Table,
    Snippet,
    Brace,
    InlineTag,
    BlockQuote,
}

const TAG_CONTEXTS: &[Ctx] = &[Ctx::Snippet, Ctx::InlineTag];
const BRACE_CONTEXTS: &[Ctx] = &[Ctx::Snippet, Ctx::InlineTag, Ctx::Brace];
const PRESERVE_FORMATTING_CONTEXTS: &[Ctx] =
    &[Ctx::HtmlPre, Ctx::Table, Ctx::HtmlCode, Ctx::Snippet];

/// Lexing failed (Java's LexException, or a failed `verify`): the input is returned unchanged.
#[derive(Debug)]
struct LexError;

type MdPositions = HashMap<usize, VecDeque<Token>>;

struct Lexer<'a> {
    input: &'a str,
    pos: usize,
    token_end: usize,
    classic: bool,
    md: MdPositions,
    /// Bottom to top.
    ctx: Vec<Ctx>,
    something_since_newline: bool,
}

fn lex(input: &str, classic: bool) -> Result<Vec<Token>, LexError> {
    let input = input.replace("\r\n", "\n").replace('\r', "\n");
    let md = if classic {
        HashMap::new()
    } else {
        markdown::parse(&input).ok_or(LexError)?
    };
    let mut lexer = Lexer {
        input: &input,
        pos: 0,
        token_end: 0,
        classic,
        md,
        ctx: Vec::new(),
        something_since_newline: false,
    };
    lexer.generate_tokens()
}

impl Lexer<'_> {
    fn generate_tokens(&mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = vec![Token::new(
            K::BeginJavadoc,
            if self.classic { "/**" } else { "///" },
        )];
        while !self.is_exhausted() {
            loop {
                let mut more_markdown = false;
                let at = self.md.get(&self.pos).cloned().unwrap_or_default();
                for t in at {
                    let t = self.process_markdown_token(t);
                    if !t.v.is_empty() {
                        if !self.input[self.pos..].starts_with(t.v.as_str()) {
                            return Err(LexError);
                        }
                        self.pos += t.v.len();
                        more_markdown = true;
                    }
                    tokens.push(t);
                }
                if !more_markdown {
                    break;
                }
            }
            if self.is_exhausted() {
                break;
            }
            let k = self.consume_token()?;
            let v = &self.input[self.pos..self.token_end];
            self.pos = self.token_end;
            tokens.push(Token::new(k, v));
        }
        let at = self.md.get(&self.pos).cloned().unwrap_or_default();
        for t in at {
            let t = self.process_markdown_token(t);
            tokens.push(t);
        }
        self.check_matching_tags()?;
        tokens.push(Token::new(
            K::EndJavadoc,
            if self.classic { "*/" } else { "" },
        ));
        let mut result = join_adjacent_literals_and_adjacent_whitespace(tokens);
        if self.classic {
            result = infer_paragraph_tags(result);
        }
        result = optionalize_spaces_after_links(result);
        Ok(deindent_pre_code_blocks(result))
    }

    fn process_markdown_token(&mut self, t: Token) -> Token {
        match t.k {
            K::MdCodeSpanStart => {
                self.ctx.push(Ctx::MarkdownCode);
                Token::new(K::Literal, t.v)
            }
            K::MdCodeSpanEnd => {
                self.pop_until(Ctx::MarkdownCode);
                Token::new(K::Literal, t.v)
            }
            K::MdBlockQuoteOpen => {
                self.ctx.push(Ctx::BlockQuote);
                t
            }
            K::MdBlockQuoteClose => {
                self.pop_until(Ctx::BlockQuote);
                t
            }
            _ => t,
        }
    }

    fn is_exhausted(&self) -> bool {
        self.pos == self.input.len()
    }

    fn try_consume(&mut self, s: &str) -> bool {
        if self.input[self.pos..].starts_with(s) {
            self.token_end = self.pos + s.len();
            true
        } else {
            false
        }
    }

    fn try_regex(&mut self, f: impl Fn(&str) -> Option<usize>) -> bool {
        match f(&self.input[self.pos..]) {
            Some(n) => {
                self.token_end = self.pos + n;
                true
            }
            None => false,
        }
    }

    fn contains(&self, c: Ctx) -> bool {
        self.ctx.contains(&c)
    }

    fn contains_any(&self, cs: &[Ctx]) -> bool {
        self.ctx.iter().any(|c| cs.contains(c))
    }

    fn pop_until(&mut self, c: Ctx) {
        if self.contains(c) {
            while self.ctx.pop() != Some(c) {}
        }
    }

    fn preserve_existing_formatting(&self) -> bool {
        self.contains_any(PRESERVE_FORMATTING_CONTEXTS)
    }

    fn check_matching_tags(&self) -> Result<(), LexError> {
        if self.ctx.is_empty() {
            Ok(())
        } else {
            Err(LexError)
        }
    }

    fn literal_pattern(&self) -> fn(&str) -> Option<usize> {
        if self.classic {
            re_classic_literal
        } else {
            re_markdown_literal
        }
    }

    fn consume_literal(&mut self) -> Result<K, LexError> {
        if self.try_regex(self.literal_pattern()) {
            Ok(K::Literal)
        } else {
            Err(LexError)
        }
    }

    fn consume_token(&mut self) -> Result<K, LexError> {
        let preserve = self.preserve_existing_formatting();

        if self.try_regex(re_newline) {
            self.something_since_newline = false;
            return Ok(if preserve {
                K::ForcedNewline
            } else {
                K::Whitespace
            });
        }

        if !self.classic
            && !self.something_since_newline
            && self.contains(Ctx::BlockQuote)
            && self.try_regex(re_blockquote_marker)
        {
            return Ok(K::BlockQuoteMarker);
        }

        if self.try_consume(" ") || self.try_consume("\t") {
            return Ok(if preserve { K::Literal } else { K::Whitespace });
        }

        if self.contains(Ctx::MarkdownCode) {
            return if self.try_regex(re_word_in_code_span) {
                Ok(K::Literal)
            } else {
                Err(LexError)
            };
        }
        if !self.classic {
            if self.try_regex(re_markdown_hard_line_break) {
                self.something_since_newline = false;
                return Ok(K::MdHardLineBreak);
            } else if self.try_regex(re_backslash_plus_character) {
                self.something_since_newline = true;
                return Ok(K::Literal);
            }
        }

        if !self.something_since_newline && self.try_regex(re_footer_tag) {
            self.check_matching_tags()?;
            self.something_since_newline = true;
            return Ok(K::FooterTag);
        }
        self.something_since_newline = true;

        if self.try_regex(re_snippet_tag_open) {
            if self.contains_any(BRACE_CONTEXTS) {
                self.ctx.push(Ctx::Brace);
                return Ok(K::Literal);
            } else {
                self.ctx.push(Ctx::Snippet);
                return Ok(K::SnippetBegin);
            }
        } else if self.try_regex(re_inline_tag_open) {
            self.ctx.push(Ctx::InlineTag);
            return Ok(K::Literal);
        } else if self.try_consume("{") {
            if self.contains_any(BRACE_CONTEXTS) {
                self.ctx.push(Ctx::Brace);
            }
            return Ok(K::Literal);
        } else if self.try_consume("}") {
            let popped = match self.ctx.last() {
                Some(c) if BRACE_CONTEXTS.contains(c) => self.ctx.pop(),
                _ => None,
            };
            return Ok(if popped == Some(Ctx::Snippet) {
                K::SnippetEnd
            } else {
                K::Literal
            });
        }

        if self.contains_any(TAG_CONTEXTS) {
            return self.consume_literal();
        }

        let tag = |names: &'static [&'static str], close: bool| {
            move |s: &str| re_html_tag(s, names, close)
        };

        if self.try_regex(tag(&["pre"], false)) {
            self.ctx.push(Ctx::HtmlPre);
            return Ok(if preserve { K::Literal } else { K::PreOpen });
        } else if self.try_regex(tag(&["pre"], true)) {
            self.pop_until(Ctx::HtmlPre);
            return Ok(if self.preserve_existing_formatting() {
                K::Literal
            } else {
                K::PreClose
            });
        }

        if self.try_regex(tag(&["code"], false)) {
            self.ctx.push(Ctx::HtmlCode);
            return Ok(if preserve { K::Literal } else { K::CodeOpen });
        } else if self.try_regex(tag(&["code"], true)) {
            self.pop_until(Ctx::HtmlCode);
            return Ok(if self.preserve_existing_formatting() {
                K::Literal
            } else {
                K::CodeClose
            });
        }

        if self.try_regex(tag(&["table"], false)) {
            self.ctx.push(Ctx::Table);
            return Ok(if preserve { K::Literal } else { K::TableOpen });
        } else if self.try_regex(tag(&["table"], true)) {
            self.pop_until(Ctx::Table);
            return Ok(if self.preserve_existing_formatting() {
                K::Literal
            } else {
                K::TableClose
            });
        }

        if preserve {
            return self.consume_literal();
        }

        const LISTS: &[&str] = &["ul", "ol", "dl"];
        const ITEMS: &[&str] = &["li", "dt", "dd"];
        const HEADERS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];
        let simple: [(&'static [&'static str], bool, K); 11] = [
            (&["p"], false, K::ParagraphOpen),
            (&["p"], true, K::ParagraphClose),
            (LISTS, false, K::ListOpen),
            (LISTS, true, K::ListClose),
            (ITEMS, false, K::ListItemOpen),
            (ITEMS, true, K::ListItemClose),
            (&["blockquote"], false, K::BlockQuoteOpen),
            (&["blockquote"], true, K::BlockQuoteClose),
            (HEADERS, false, K::HeaderOpen),
            (HEADERS, true, K::HeaderClose),
            (&["br"], false, K::Br),
        ];
        for (names, close, k) in simple {
            if self.try_regex(tag(names, close)) {
                return Ok(k);
            }
        }
        if self.try_regex(|s| re_moe_comment(s, "begin")) {
            return Ok(K::MoeBegin);
        } else if self.try_regex(|s| re_moe_comment(s, "end")) {
            return Ok(K::MoeEnd);
        } else if self.try_regex(re_html_comment) {
            return Ok(K::HtmlComment);
        }
        self.consume_literal()
    }
}

// Lexer patterns. Each returns the length of the match anchored at the start of `s`.

/// `[ \t]*\n`
fn re_newline(s: &str) -> Option<usize> {
    let n = s.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    (s.as_bytes().get(n) == Some(&b'\n')).then_some(n + 1)
}

/// `> ?`
fn re_blockquote_marker(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (b.first() == Some(&b'>')).then(|| if b.get(1) == Some(&b' ') { 2 } else { 1 })
}

/// `@(param\s+<\w+>|[a-z]\w*)`
fn re_footer_tag(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.first() != Some(&b'@') {
        return None;
    }
    if s[1..].starts_with("param") {
        let mut i = 6;
        while i < b.len() && is_jspace(b[i] as char) {
            i += 1;
        }
        if i > 6 && b.get(i) == Some(&b'<') {
            i += 1;
            let start = i;
            while i < b.len() && is_w(b[i]) {
                i += 1;
            }
            if i > start && b.get(i) == Some(&b'>') {
                return Some(i + 1);
            }
        }
    }
    if b.len() > 1 && b[1].is_ascii_lowercase() {
        let mut i = 2;
        while i < b.len() && is_w(b[i]) {
            i += 1;
        }
        return Some(i);
    }
    None
}

/// `<!--\s*MOE:<kind>_intracomment_strip\s*-->`
fn re_moe_comment(s: &str, kind: &str) -> Option<usize> {
    let rest = s.strip_prefix("<!--")?;
    let rest = rest.trim_start_matches(is_jspace);
    let rest = rest.strip_prefix("MOE:")?.strip_prefix(kind)?;
    let rest = rest.strip_prefix("_intracomment_strip")?;
    let rest = rest.trim_start_matches(is_jspace).strip_prefix("-->")?;
    Some(s.len() - rest.len())
}

/// `<!--.*?-->` (DOTALL)
fn re_html_comment(s: &str) -> Option<usize> {
    if !s.starts_with("<!--") {
        return None;
    }
    s[4..].find("-->").map(|i| 4 + i + 3)
}

/// `<(?:names)\b[^>]*>` or `</(?:names)\b[^>]*>`, case-insensitive.
fn re_html_tag(s: &str, names: &[&str], close: bool) -> Option<usize> {
    let prefix = if close { "</" } else { "<" };
    let rest = s.strip_prefix(prefix)?;
    for name in names {
        let n = name.len();
        if rest.len() >= n && rest.as_bytes()[..n].eq_ignore_ascii_case(name.as_bytes()) {
            let after = &rest[n..];
            if after.chars().next().is_none_or(|c| !is_java_word(c)) {
                return after.find('>').map(|gt| prefix.len() + n + gt + 1);
            }
        }
    }
    None
}

/// `[{]@snippet\b`
fn re_snippet_tag_open(s: &str) -> Option<usize> {
    let after = s.strip_prefix("{@snippet")?;
    after
        .chars()
        .next()
        .is_none_or(|c| !is_java_word(c))
        .then_some(9)
}

/// `[{]@\w*`
fn re_inline_tag_open(s: &str) -> Option<usize> {
    let after = s.strip_prefix("{@")?;
    Some(2 + after.bytes().take_while(|&b| is_w(b)).count())
}

/// `.[^ \t\n`]*`
fn re_word_in_code_span(s: &str) -> Option<usize> {
    let c = s.chars().next()?;
    if is_line_terminator(c) {
        return None;
    }
    let rest = &s[c.len_utf8()..];
    let n = rest.find([' ', '\t', '\n', '`']).unwrap_or(rest.len());
    Some(c.len_utf8() + n)
}

/// `\\[ \t]*\n`
fn re_markdown_hard_line_break(s: &str) -> Option<usize> {
    let rest = s.strip_prefix('\\')?;
    re_newline(rest).map(|n| n + 1)
}

/// `\\.`
fn re_backslash_plus_character(s: &str) -> Option<usize> {
    let c = s.strip_prefix('\\')?.chars().next()?;
    (!is_line_terminator(c)).then(|| 1 + c.len_utf8())
}

/// `.[^ \t\n@<{}*]*` (DOTALL)
fn re_classic_literal(s: &str) -> Option<usize> {
    let c = s.chars().next()?;
    let rest = &s[c.len_utf8()..];
    let n = rest
        .find([' ', '\t', '\n', '@', '<', '{', '}', '*'])
        .unwrap_or(rest.len());
    Some(c.len_utf8() + n)
}

/// `.\p{IsAlphabetic}*` (DOTALL)
fn re_markdown_literal(s: &str) -> Option<usize> {
    let c = s.chars().next()?;
    let rest = &s[c.len_utf8()..];
    let n = rest
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len());
    Some(c.len_utf8() + n)
}

fn has_multiple_newlines(s: &str) -> bool {
    s.bytes().filter(|&b| b == b'\n').count() > 1
}

fn join_adjacent_literals_and_adjacent_whitespace(input: Vec<Token>) -> Vec<Token> {
    let mut output = Vec::new();
    let mut accumulated = String::new();
    let mut it = input.into_iter().peekable();
    while let Some(next) = it.peek() {
        if next.k == K::Literal {
            accumulated.push_str(&it.next().unwrap().v);
            continue;
        }
        if accumulated.is_empty() {
            if next.k == K::Whitespace {
                let ws = consume_adjacent_whitespace(&mut it);
                output.push(Token::new(K::Whitespace, ws));
            } else {
                output.push(it.next().unwrap());
            }
            continue;
        }
        let seen_whitespace = consume_adjacent_whitespace(&mut it);
        let next = it.peek().expect("EndJavadoc is last");
        if next.k == K::Literal && next.v.starts_with('@') {
            accumulated.push(' ');
            accumulated.push_str(&it.next().unwrap().v);
            continue;
        }
        if seen_whitespace.contains('\n')
            && !has_multiple_newlines(&seen_whitespace)
            && is_hyphenated_word_end(&accumulated)
            && next.k == K::Literal
            && next.v.chars().next().is_some_and(is_word_char_utf16)
            && next.v != "and"
            && next.v != "or"
        {
            accumulated.push_str(&it.next().unwrap().v);
            continue;
        }
        output.push(Token::new(K::Literal, std::mem::take(&mut accumulated)));
        if !seen_whitespace.is_empty() {
            output.push(Token::new(K::Whitespace, seen_whitespace));
        }
    }
    output
}

fn is_hyphenated_word_end(s: &str) -> bool {
    let mut rev = s.chars().rev();
    rev.next() == Some('-') && rev.next().is_some_and(is_word_char_utf16)
}

fn consume_adjacent_whitespace(it: &mut std::iter::Peekable<std::vec::IntoIter<Token>>) -> String {
    let mut seen = String::new();
    while let Some(t) = it.next_if(|t| t.k == K::Whitespace) {
        seen.push_str(&t.v);
    }
    seen
}

fn infer_paragraph_tags(input: Vec<Token>) -> Vec<Token> {
    let mut output = Vec::new();
    let mut it = input.into_iter().peekable();
    while let Some(t) = it.next() {
        let is_literal = t.k == K::Literal;
        output.push(t);
        if is_literal
            && let Some(ws) = it.next_if(|n| n.k == K::Whitespace && has_multiple_newlines(&n.v))
        {
            output.push(ws);
            if it.peek().is_some_and(|n| n.k == K::Literal) {
                output.push(Token::new(K::ParagraphOpen, "<p>"));
            }
        }
    }
    output
}

fn optionalize_spaces_after_links(input: Vec<Token>) -> Vec<Token> {
    let mut output = Vec::new();
    let mut it = input.into_iter().peekable();
    while let Some(t) = it.next() {
        let is_link = t.k == K::Literal
            && t.v.starts_with("href=")
            && t.v.ends_with('>')
            && t.v.find('>') == Some(t.v.len() - 1);
        output.push(t);
        if is_link && let Some(ws) = it.next_if(|n| n.k == K::Whitespace) {
            output.push(Token::new(K::OptionalLineBreak, ws.v));
        }
    }
    output
}

/// `[ \t]*[{]@code`, as a full match.
fn is_pre_code_start(s: &str) -> bool {
    s.trim_start_matches([' ', '\t']) == "{@code"
}

fn deindent_pre_code_blocks(input: Vec<Token>) -> Vec<Token> {
    let mut output = Vec::new();
    let mut it = input.into_iter().peekable();
    while let Some(t) = it.next() {
        if t.k != K::PreOpen {
            output.push(t);
            continue;
        }
        output.push(t);
        let mut initial_newlines = Vec::new();
        while let Some(nl) = it.next_if(|n| n.k == K::ForcedNewline) {
            initial_newlines.push(nl);
        }
        if !it
            .peek()
            .is_some_and(|n| n.k == K::Literal && is_pre_code_start(&n.v))
        {
            output.extend(initial_newlines);
            output.extend(it.next());
            continue;
        }
        deindent_pre_code_block(&mut output, &mut it);
    }
    output
}

fn deindent_pre_code_block(
    output: &mut Vec<Token>,
    it: &mut std::iter::Peekable<std::vec::IntoIter<Token>>,
) {
    let first = it.next().unwrap();
    output.push(Token::new(K::Literal, jtrim(&first.v)));
    let mut saved: VecDeque<Token> = VecDeque::new();
    while let Some(t) = it.next_if(|n| n.k != K::PreClose) {
        saved.push_back(t);
    }
    while saved.front().is_some_and(|t| t.k == K::ForcedNewline) {
        saved.pop_front();
    }
    while saved.back().is_some_and(|t| t.k == K::ForcedNewline) {
        saved.pop_back();
    }
    let Some(last) = saved.back() else {
        return;
    };

    // move the trailing `}` to its own line
    let mut trailing_brace = false;
    if last.k == K::Literal && last.v.ends_with('}') {
        let last = saved.pop_back().unwrap();
        if jlen(&last.v) > 1 {
            saved.push_back(Token::new(K::Literal, &last.v[..last.v.len() - 1]));
            saved.push_back(Token::new(K::ForcedNewline, ""));
        }
        trailing_brace = true;
    }

    let trim = saved
        .iter()
        .filter(|t| t.k == K::Literal)
        .filter_map(|t| t.v.bytes().position(|b| b != b' '))
        .min();

    output.push(Token::new(K::ForcedNewline, "\n"));
    for t in saved {
        match trim {
            Some(trim) if t.k == K::Literal && trim > 0 && jlen(&t.v) > trim => {
                output.push(Token::new(K::Literal, &t.v[trim..]));
            }
            _ => output.push(t),
        }
    }
    if trailing_brace {
        output.push(Token::new(K::Literal, "}"));
    } else {
        output.push(Token::new(K::ForcedNewline, "\n"));
    }
}

// ---------------------------------------------------------------------------------------------
// JavadocWriter

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Ws {
    None,
    Whitespace,
    Newline,
    BlankLine,
}

enum Indent {
    List(usize),
    ListItem(usize),
    BlockQuote,
}

struct Writer {
    block_indent: usize,
    classic: bool,
    max_line_length: usize,
    out: String,
    continuing_list_item_of_innermost_list: bool,
    continuing_footer_tag: bool,
    /// Bottom to top.
    indent_stack: Vec<Indent>,
    post_write_modified_continuing_list_stack: usize,
    remaining_on_line: i64,
    at_start_of_line: bool,
    requested_whitespace: Ws,
    requested_moe_begin: Option<String>,
    indent_for_moe_end: String,
    wrote_anything_significant: bool,
}

impl Writer {
    fn new(block_indent: usize, classic: bool, max_line_length: usize) -> Writer {
        Writer {
            block_indent,
            classic,
            max_line_length,
            out: String::new(),
            continuing_list_item_of_innermost_list: false,
            continuing_footer_tag: false,
            indent_stack: Vec::new(),
            post_write_modified_continuing_list_stack: 0,
            remaining_on_line: 0,
            at_start_of_line: false,
            requested_whitespace: Ws::None,
            requested_moe_begin: None,
            indent_for_moe_end: String::new(),
            wrote_anything_significant: false,
        }
    }

    fn request_whitespace(&mut self, ws: Ws) {
        self.requested_whitespace = self.requested_whitespace.max(ws);
    }

    fn request_blank_line(&mut self) {
        self.request_whitespace(Ws::BlankLine);
    }

    fn request_newline(&mut self) {
        self.request_whitespace(Ws::Newline);
    }

    fn pop_indent_until(&mut self, f: impl Fn(&Indent) -> bool) {
        if self.indent_stack.iter().any(&f) {
            while let Some(i) = self.indent_stack.pop() {
                if f(&i) {
                    break;
                }
            }
        }
    }

    fn write_begin_javadoc(&mut self) {
        if self.classic {
            self.out.push_str("/**");
            self.write_newline(true);
        } else {
            self.out.push_str("/// ");
            self.remaining_on_line = self.max_line_length as i64 - self.block_indent as i64 - 4;
        }
    }

    fn write_end_javadoc(&mut self) {
        if self.classic {
            self.out.push('\n');
            self.append_spaces(self.block_indent + 1);
            self.out.push_str("*/");
        }
    }

    fn write_footer_javadoc_tag_start(&mut self, v: &str) {
        self.continuing_list_item_of_innermost_list = false;
        self.indent_stack.clear();
        self.post_write_modified_continuing_list_stack = 0;
        if !self.continuing_footer_tag {
            self.request_blank_line();
        } else {
            self.continuing_footer_tag = false;
            self.request_newline();
        }
        self.write_token(K::FooterTag, v);
        self.continuing_footer_tag = true;
    }

    fn write_list_open(&mut self, v: &str) {
        if self.classic {
            self.request_blank_line();
        }
        self.write_token(K::ListOpen, v);
        self.continuing_list_item_of_innermost_list = false;
        let indent = if v.is_empty() { 0 } else { 2 };
        self.indent_stack.push(Indent::List(indent));
        self.post_write_modified_continuing_list_stack += 1;
        self.request_newline();
    }

    fn write_list_close(&mut self, v: &str) {
        if self.classic {
            self.request_newline();
        }
        self.pop_indent_until(|i| matches!(i, Indent::List(_)));
        self.write_token(K::ListClose, v);
        self.post_write_modified_continuing_list_stack = self
            .post_write_modified_continuing_list_stack
            .saturating_sub(1);
        if self.classic {
            self.request_blank_line();
        }
    }

    fn write_list_item_open(&mut self, v: &str) {
        self.request_newline();
        if self.continuing_list_item_of_innermost_list {
            self.continuing_list_item_of_innermost_list = false;
            self.pop_indent_until(|i| matches!(i, Indent::ListItem(_)));
        }
        self.write_token(K::ListItemOpen, v);
        self.continuing_list_item_of_innermost_list = true;
        self.indent_stack.push(Indent::ListItem(jlen(v)));
    }

    fn write_paragraph_open(&mut self, v: &str) {
        if !self.wrote_anything_significant {
            return;
        }
        self.request_blank_line();
        self.write_token(K::ParagraphOpen, v);
    }

    fn write_moe_end_strip_comment(&mut self, v: &str) {
        self.requested_whitespace = Ws::None;
        self.write_newline(false);
        self.out.push_str(&self.indent_for_moe_end);
        self.write_token(K::MoeEnd, v);
        self.request_newline();
    }

    fn write_html_comment(&mut self, v: &str) {
        self.request_newline();
        let lines = java_lines(v);
        self.write_token(K::HtmlComment, lines[0]);
        for line in &lines[1..] {
            self.write_newline(false);
            self.out.push_str(line);
            self.remaining_on_line -= jlen(line) as i64;
        }
        self.request_newline();
    }

    fn write_markdown_fenced_code_block(&mut self, t: &Token) {
        let fence = t.fence.as_ref().expect("fenced code token");
        if !self.at_start_of_line {
            self.request_blank_line();
        }
        self.flush_whitespace();
        self.out.push_str(&fence.start);
        for line in java_lines(&fence.literal) {
            self.write_newline(true);
            self.out.push_str(line);
        }
        self.write_newline(true);
        self.out.push_str(&fence.end);
        self.wrote_anything_significant = true;
        self.request_blank_line();
    }

    fn write_markdown_table(&mut self, v: &str) {
        if !self.at_start_of_line {
            self.request_blank_line();
        }
        self.flush_whitespace();
        let lines = java_lines(v);
        self.out.push_str(lines[0]);
        for line in &lines[1..] {
            self.write_newline(false);
            self.out.push_str(line);
        }
        self.wrote_anything_significant = true;
        self.request_blank_line();
    }

    fn flush_whitespace(&mut self) {
        if self.requested_moe_begin.is_some() {
            self.request_newline();
        }
        if !self.wrote_anything_significant {
            self.requested_whitespace = Ws::None;
        }
        if self.classic
            && self.requested_whitespace == Ws::BlankLine
            && (self.post_write_modified_continuing_list_stack > 0 || self.continuing_footer_tag)
        {
            self.requested_whitespace = Ws::Newline;
        }
        if self.requested_whitespace == Ws::BlankLine {
            self.write_blank_line();
            self.requested_whitespace = Ws::None;
        } else if self.requested_whitespace == Ws::Newline {
            self.write_newline(true);
            self.requested_whitespace = Ws::None;
        }
    }

    fn write_token(&mut self, k: K, v: &str) {
        if v.is_empty() {
            return;
        }
        self.flush_whitespace();
        let need_whitespace = self.requested_whitespace == Ws::Whitespace;
        let len = jlen(v) as i64;
        if !self.at_start_of_line && len + i64::from(need_whitespace) > self.remaining_on_line {
            self.write_newline(true);
        }
        if !self.at_start_of_line && need_whitespace {
            self.out.push(' ');
            self.remaining_on_line -= 1;
        }
        if let Some(moe) = self.requested_moe_begin.take() {
            self.out.push_str(&moe);
            self.indent_for_moe_end = self.inner_indent_string();
            self.wrote_anything_significant = true;
            self.request_newline();
            self.write_token(k, v);
            return;
        }
        self.out.push_str(v);
        if !k.is_start_of_line() {
            self.at_start_of_line = false;
        }
        self.remaining_on_line -= len;
        self.requested_whitespace = Ws::None;
        self.wrote_anything_significant = true;
    }

    fn write_newline_start(&mut self) {
        self.out.push('\n');
        self.append_spaces(self.block_indent + usize::from(self.classic));
        self.out.push_str(if self.classic { "*" } else { "///" });
    }

    fn write_blank_line(&mut self) {
        self.write_newline_start();
        let indent = self.inner_indent_string();
        if indent.contains('>') {
            self.out.push(' ');
            self.out.push_str(indent.trim_end());
        }
        self.write_newline(true);
    }

    fn write_newline(&mut self, auto_indent: bool) {
        self.write_newline_start();
        self.append_spaces(1);
        self.remaining_on_line = self.max_line_length as i64
            - self.block_indent as i64
            - if self.classic { 3 } else { 4 };
        if auto_indent {
            let indent = self.inner_indent_string();
            self.out.push_str(&indent);
            self.remaining_on_line -= jlen(&indent) as i64;
        }
        self.at_start_of_line = true;
    }

    fn inner_indent_string(&self) -> String {
        let mut sb = String::new();
        if self.continuing_footer_tag {
            sb.push_str(if self.classic { "    " } else { "  " });
        }
        for indent in &self.indent_stack {
            match indent {
                Indent::List(w) | Indent::ListItem(w) => {
                    sb.extend(std::iter::repeat_n(' ', *w));
                }
                Indent::BlockQuote => sb.push_str("> "),
            }
        }
        sb
    }

    fn append_spaces(&mut self, n: usize) {
        self.out.extend(std::iter::repeat_n(' ', n));
    }
}

// ---------------------------------------------------------------------------------------------
// MarkdownPositions, with a minimal port of the commonmark-java 0.29 block and inline parsers.

mod markdown {
    use super::{K, MdPositions, Token, jtrim};

    /// Block types of the commonmark document tree. Blocks gjf rejects (thematic breaks, indented
    /// code blocks, setext headings, link reference definitions) abort parsing instead.
    #[derive(Clone)]
    enum B {
        Document,
        BlockQuote,
        List {
            ordered: bool,
            marker: u8,
        },
        ListItem {
            marker_indent: usize,
            content_indent: usize,
        },
        Paragraph {
            /// Input ranges of the paragraph lines.
            lines: Vec<(usize, usize)>,
            /// All lines ever added, including ones later moved to a table.
            all_lines: Vec<(usize, usize)>,
        },
        Heading {
            content: Option<(usize, usize)>,
        },
        Fenced {
            ch: u8,
            open_len: usize,
            close_len: Option<usize>,
            indent: usize,
            first_line: Option<String>,
            other_lines: String,
        },
        Html {
            kind: u8,
            finished: bool,
        },
        Table {
            can_lazy: bool,
        },
    }

    struct Node {
        b: B,
        parent: usize,
        children: Vec<usize>,
        spans: Vec<(usize, usize)>,
    }

    enum Cont {
        Index(usize),
        Column(usize),
        Finished,
    }

    struct Start {
        blocks: Vec<B>,
        pos: Cont,
        replace_paragraph_lines: usize,
    }

    struct Parser<'a> {
        input: &'a str,
        nodes: Vec<Node>,
        /// Open blocks with their source index, bottom to top.
        open: Vec<(usize, usize)>,
        line: &'a str,
        line_start: usize,
        index: usize,
        column: usize,
        column_is_in_tab: bool,
        next_non_space: usize,
        next_non_space_column: usize,
        indent: usize,
        blank: bool,
        bail: bool,
    }

    /// Returns None if gjf would reject the markdown (UnsupportedOperationException) or this port
    /// is not sure what commonmark-java would do.
    pub(super) fn parse(input: &str) -> Option<MdPositions> {
        if input.contains('\0') {
            return None;
        }
        let mut p = Parser {
            input,
            nodes: vec![Node {
                b: B::Document,
                parent: 0,
                children: Vec::new(),
                spans: Vec::new(),
            }],
            open: vec![(0, 0)],
            line: "",
            line_start: 0,
            index: 0,
            column: 0,
            column_is_in_tab: false,
            next_non_space: 0,
            next_non_space_column: 0,
            indent: 0,
            blank: false,
            bail: false,
        };
        let mut line_start = 0;
        while let Some(nl) = input[line_start..].find('\n') {
            p.parse_line(line_start, line_start + nl);
            if p.bail {
                return None;
            }
            line_start += nl + 1;
        }
        if !input.is_empty() && (line_start == 0 || line_start < input.len()) {
            p.parse_line(line_start, input.len());
        }
        let n = p.open.len();
        p.close_block_parsers(n);
        if p.bail {
            return None;
        }
        let mut v = Visitor {
            p: &p,
            positions: MdPositions::new(),
        };
        v.visit(0)?;
        Some(v.positions)
    }

    fn is_container(b: &B) -> bool {
        matches!(
            b,
            B::Document | B::BlockQuote | B::List { .. } | B::ListItem { .. }
        )
    }

    fn is_space_or_tab(s: &[u8], i: usize) -> bool {
        i < s.len() && (s[i] == b' ' || s[i] == b'\t')
    }

    fn is_space_tab_or_end(s: &[u8], i: usize) -> bool {
        i >= s.len() || s[i] == b' ' || s[i] == b'\t'
    }

    fn skip_space_tab(s: &[u8], mut i: usize) -> usize {
        while i < s.len() && (s[i] == b' ' || s[i] == b'\t') {
            i += 1;
        }
        i
    }

    fn is_jspace_b(b: u8) -> bool {
        matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
    }

    impl<'a> Parser<'a> {
        fn lb(&self) -> &'a [u8] {
            self.line.as_bytes()
        }

        fn parse_line(&mut self, start: usize, end: usize) {
            self.line = &self.input[start..end];
            self.line_start = start;
            self.index = 0;
            self.column = 0;
            self.column_is_in_tab = false;

            let mut matches = 1;
            let mut i = 1;
            while i < self.open.len() {
                self.find_next_non_space();
                let id = self.open[i].0;
                match self.try_continue(id) {
                    Some(c) => {
                        self.open[i].1 = self.index;
                        match c {
                            Cont::Finished => {
                                self.add_source_spans();
                                let n = self.open.len() - i;
                                self.close_block_parsers(n);
                                return;
                            }
                            Cont::Index(x) => self.set_new_index(x),
                            Cont::Column(x) => self.set_new_column(x),
                        }
                        matches += 1;
                    }
                    None => break,
                }
                i += 1;
            }

            let mut unmatched = self.open.len() - matches;
            let mut block = self.open[matches - 1].0;
            let mut started_new_block = false;
            let mut last_index = self.index;
            let mut try_block_starts = matches!(self.nodes[block].b, B::Paragraph { .. })
                || is_container(&self.nodes[block].b);
            while try_block_starts {
                last_index = self.index;
                self.find_next_non_space();
                if self.blank {
                    self.set_new_index(self.next_non_space);
                    break;
                }
                let start = self.find_block_start(block);
                if self.bail {
                    return;
                }
                let Some(start) = start else {
                    self.set_new_index(self.next_non_space);
                    break;
                };
                started_new_block = true;
                let source_index = self.index;
                if unmatched > 0 {
                    self.close_block_parsers(unmatched);
                    unmatched = 0;
                }
                match start.pos {
                    Cont::Index(x) => self.set_new_index(x),
                    Cont::Column(x) => self.set_new_column(x),
                    Cont::Finished => {}
                }
                let mut replaced = None;
                if start.replace_paragraph_lines >= 1 {
                    let active = self.active();
                    if matches!(self.nodes[active].b, B::Paragraph { .. }) {
                        replaced = Some(self.remove_lines(active, start.replace_paragraph_lines));
                        self.close_block_parsers(1);
                    }
                }
                for b in start.blocks {
                    let id = self.new_node(b);
                    self.add_child(id, source_index);
                    if let Some(r) = &replaced {
                        self.nodes[id].spans = r.clone();
                    }
                    block = id;
                    try_block_starts = is_container(&self.nodes[id].b);
                }
            }

            let active = self.active();
            if !started_new_block && !self.blank && self.can_have_lazy_continuation_lines(active) {
                self.open.last_mut().unwrap().1 = last_index;
                self.add_line();
            } else {
                if unmatched > 0 {
                    self.close_block_parsers(unmatched);
                }
                if !is_container(&self.nodes[block].b) {
                    self.add_line();
                } else if !self.blank {
                    let id = self.new_node(B::Paragraph {
                        lines: Vec::new(),
                        all_lines: Vec::new(),
                    });
                    self.add_child(id, last_index);
                    self.add_line();
                } else {
                    self.add_source_spans();
                }
            }
        }

        fn active(&self) -> usize {
            self.open.last().unwrap().0
        }

        fn can_have_lazy_continuation_lines(&self, id: usize) -> bool {
            match self.nodes[id].b {
                B::Paragraph { .. } => true,
                B::Table { can_lazy } => can_lazy,
                _ => false,
            }
        }

        fn new_node(&mut self, b: B) -> usize {
            self.nodes.push(Node {
                b,
                parent: 0,
                children: Vec::new(),
                spans: Vec::new(),
            });
            self.nodes.len() - 1
        }

        fn find_next_non_space(&mut self) {
            let b = self.lb();
            let mut i = self.index;
            let mut cols = self.column;
            self.blank = true;
            while i < b.len() {
                match b[i] {
                    b' ' => {
                        i += 1;
                        cols += 1;
                    }
                    b'\t' => {
                        i += 1;
                        cols += 4 - cols % 4;
                    }
                    _ => {
                        self.blank = false;
                        break;
                    }
                }
            }
            self.next_non_space = i;
            self.next_non_space_column = cols;
            self.indent = cols - self.column;
        }

        fn set_new_index(&mut self, new_index: usize) {
            if new_index >= self.next_non_space {
                self.index = self.next_non_space;
                self.column = self.next_non_space_column;
            }
            while self.index < new_index && self.index != self.line.len() {
                self.advance();
            }
            self.column_is_in_tab = false;
        }

        fn set_new_column(&mut self, new_column: usize) {
            if new_column >= self.next_non_space_column {
                self.index = self.next_non_space;
                self.column = self.next_non_space_column;
            }
            let mut last_was_tab = false;
            while self.column < new_column && self.index != self.line.len() {
                last_was_tab = self.lb()[self.index] == b'\t';
                self.advance();
            }
            if self.column > new_column {
                if !last_was_tab {
                    self.bail = true;
                }
                self.index -= 1;
                self.column = new_column;
                self.column_is_in_tab = true;
            } else {
                self.column_is_in_tab = false;
            }
        }

        fn advance(&mut self) {
            let c = self.line[self.index..].chars().next().unwrap();
            self.index += c.len_utf8();
            if c == '\t' {
                self.column += 4 - self.column % 4;
            } else {
                self.column += c.len_utf16();
            }
        }

        fn add_line(&mut self) {
            if self.column_is_in_tab {
                // Content would be a tab-expanded copy whose positions differ from the input.
                self.bail = true;
                return;
            }
            let (start, end) = (
                self.line_start + self.index,
                self.line_start + self.line.len(),
            );
            let content = &self.input[start..end];
            let active = self.active();
            match &mut self.nodes[active].b {
                B::Paragraph { lines, all_lines } => {
                    lines.push((start, end));
                    all_lines.push((start, end));
                }
                B::Fenced {
                    first_line,
                    other_lines,
                    ..
                } => {
                    if first_line.is_none() {
                        *first_line = Some(content.to_string());
                    } else {
                        other_lines.push_str(content);
                        other_lines.push('\n');
                    }
                }
                B::Html { kind, finished } if html_closer_found(*kind, content) => {
                    *finished = true;
                }
                _ => {}
            }
            self.add_source_spans();
        }

        fn add_source_spans(&mut self) {
            for i in 1..self.open.len() {
                let (id, source_index) = self.open[i];
                let block_index = source_index.min(self.index);
                if self.line.len() != block_index {
                    let span = (
                        self.line_start + block_index,
                        self.line_start + self.line.len(),
                    );
                    self.nodes[id].spans.push(span);
                }
            }
        }

        fn close_block_parsers(&mut self, count: usize) {
            for _ in 0..count {
                let (id, _) = self.open.pop().unwrap();
                self.close_block(id);
            }
        }

        fn close_block(&mut self, id: usize) {
            if let B::Paragraph { lines, all_lines } = &self.nodes[id].b {
                if starts_with_link_label_colon(self.input, all_lines) {
                    // Possibly a link reference definition, which gjf does not support.
                    self.bail = true;
                }
                if lines.is_empty() {
                    let parent = self.nodes[id].parent;
                    self.nodes[parent].children.retain(|&c| c != id);
                }
            }
        }

        fn remove_lines(&mut self, id: usize, n: usize) -> Vec<(usize, usize)> {
            let node = &mut self.nodes[id];
            let keep = node.spans.len().saturating_sub(n);
            let removed = node.spans.split_off(keep);
            if let B::Paragraph { lines, .. } = &mut node.b {
                let keep = lines.len().saturating_sub(n);
                lines.truncate(keep);
            }
            removed
        }

        fn add_child(&mut self, id: usize, source_index: usize) {
            while !self.can_contain(self.active(), id) {
                self.close_block_parsers(1);
            }
            let parent = self.active();
            self.nodes[parent].children.push(id);
            self.nodes[id].parent = parent;
            self.open.push((id, source_index));
        }

        fn can_contain(&self, parent: usize, child: usize) -> bool {
            match self.nodes[parent].b {
                B::Document | B::BlockQuote | B::ListItem { .. } => true,
                B::List { .. } => matches!(self.nodes[child].b, B::ListItem { .. }),
                _ => false,
            }
        }

        fn try_continue(&mut self, id: usize) -> Option<Cont> {
            let line = self.lb();
            let nns = self.next_non_space;
            let has_children = !self.nodes[id].children.is_empty();
            match &mut self.nodes[id].b {
                B::Document | B::List { .. } => Some(Cont::Index(self.index)),
                B::BlockQuote => {
                    if self.indent < 4 && nns < line.len() && line[nns] == b'>' {
                        let mut col = self.column + self.indent + 1;
                        if is_space_or_tab(line, nns + 1) {
                            col += 1;
                        }
                        Some(Cont::Column(col))
                    } else {
                        None
                    }
                }
                B::ListItem { content_indent, .. } => {
                    if self.blank {
                        has_children.then_some(Cont::Index(nns))
                    } else if self.indent >= *content_indent {
                        Some(Cont::Column(self.column + *content_indent))
                    } else {
                        None
                    }
                }
                B::Paragraph { .. } => (!self.blank).then_some(Cont::Index(self.index)),
                B::Heading { .. } => None,
                B::Fenced {
                    ch,
                    open_len,
                    close_len,
                    indent,
                    ..
                } => {
                    if self.indent < 4 && nns < line.len() {
                        let fences = line[nns..].iter().take_while(|&&b| b == *ch).count();
                        if fences >= *open_len && skip_space_tab(line, nns + fences) == line.len() {
                            *close_len = Some(fences);
                            return Some(Cont::Finished);
                        }
                    }
                    let mut new_index = self.index;
                    let mut i = *indent;
                    while i > 0 && new_index < line.len() && line[new_index] == b' ' {
                        new_index += 1;
                        i -= 1;
                    }
                    Some(Cont::Index(new_index))
                }
                B::Html { kind, finished } => {
                    if *finished || (self.blank && *kind >= 6) {
                        None
                    } else {
                        Some(Cont::Index(self.index))
                    }
                }
                B::Table { can_lazy } => match line[nns..].iter().position(|&b| b == b'|') {
                    Some(off) => {
                        let pipe = nns + off;
                        if pipe == nns && skip_space_tab(line, pipe + 1) == line.len() {
                            *can_lazy = false;
                            None
                        } else {
                            Some(Cont::Index(self.index))
                        }
                    }
                    None => None,
                },
            }
        }

        fn paragraph_lines(&self, id: usize) -> &[(usize, usize)] {
            match &self.nodes[id].b {
                B::Paragraph { lines, .. } => lines,
                _ => &[],
            }
        }

        fn find_block_start(&mut self, matched: usize) -> Option<Start> {
            let line = self.lb();
            let nns = self.next_non_space;
            let indent = self.indent;

            // Tables (extension parsers come first).
            if let Some(&(s, e)) = self.paragraph_lines(matched).last() {
                let last = &self.input[s..e];
                if last.contains('|')
                    && let Some(columns) = parse_table_separator(&line[self.index..])
                    && columns > 0
                    && columns >= table_cell_count(last.as_bytes())
                {
                    return Some(Start {
                        blocks: vec![B::Table { can_lazy: true }],
                        pos: Cont::Index(self.index),
                        replace_paragraph_lines: 1,
                    });
                }
            }

            if indent < 4 && line[nns] == b'>' {
                let mut col = self.column + indent + 1;
                if is_space_or_tab(line, nns + 1) {
                    col += 1;
                }
                return Some(Start {
                    blocks: vec![B::BlockQuote],
                    pos: Cont::Column(col),
                    replace_paragraph_lines: 0,
                });
            }

            if indent < 4 {
                if line[nns] == b'#'
                    && let Some(content) = atx_heading(&line[nns..])
                {
                    let base = self.line_start + nns;
                    return Some(Start {
                        blocks: vec![B::Heading {
                            content: content.map(|(s, e)| (base + s, base + e)),
                        }],
                        pos: Cont::Index(line.len()),
                        replace_paragraph_lines: 0,
                    });
                }
                if is_setext_underline(&line[nns..]) && !self.paragraph_lines(matched).is_empty() {
                    // Setext headings are not supported by gjf.
                    self.bail = true;
                    return None;
                }
            }

            if indent < 4
                && let Some((ch, n)) = fence_opener(&line[nns..])
            {
                return Some(Start {
                    blocks: vec![B::Fenced {
                        ch,
                        open_len: n,
                        close_len: None,
                        indent,
                        first_line: None,
                        other_lines: String::new(),
                    }],
                    pos: Cont::Index(nns + n),
                    replace_paragraph_lines: 0,
                });
            }

            if indent < 4 && line[nns] == b'<' {
                let no_type7 = matches!(self.nodes[matched].b, B::Paragraph { .. })
                    || self.can_have_lazy_continuation_lines(self.active());
                for kind in 1..=7 {
                    if kind == 7 && no_type7 {
                        continue;
                    }
                    if html_block_opener(kind, &line[nns..]) {
                        return Some(Start {
                            blocks: vec![B::Html {
                                kind,
                                finished: false,
                            }],
                            pos: Cont::Index(self.index),
                            replace_paragraph_lines: 0,
                        });
                    }
                }
            }

            if indent < 4 && is_thematic_break(&line[nns..]) {
                // Thematic breaks are not supported by gjf.
                self.bail = true;
                return None;
            }

            if indent < 4 {
                let in_paragraph = !self.paragraph_lines(matched).is_empty();
                let marker_column = self.column + indent;
                if let Some((ordered, marker, content_column)) =
                    parse_list(line, nns, marker_column, in_paragraph)
                {
                    let item = B::ListItem {
                        marker_indent: indent,
                        content_indent: content_column - self.column,
                    };
                    let same_list = matches!(
                        self.nodes[matched].b,
                        B::List { ordered: o, marker: m } if o == ordered && m == marker
                    );
                    let blocks = if same_list {
                        vec![item]
                    } else {
                        vec![B::List { ordered, marker }, item]
                    };
                    return Some(Start {
                        blocks,
                        pos: Cont::Column(content_column),
                        replace_paragraph_lines: 0,
                    });
                }
            }

            if indent >= 4
                && !self.blank
                && !matches!(self.nodes[self.active()].b, B::Paragraph { .. })
            {
                // Indented code blocks are not supported by gjf.
                self.bail = true;
            }
            None
        }
    }

    /// Whether the paragraph starts like a link reference definition, `[label]:` (the label scan
    /// follows `LinkScanner.scanLinkLabelContent`). Definitions can only start a paragraph.
    fn starts_with_link_label_colon(input: &str, lines: &[(usize, usize)]) -> bool {
        let text = lines
            .iter()
            .map(|&(s, e)| &input[s..e])
            .collect::<Vec<_>>()
            .join("\n");
        let t = text.trim_start_matches(super::is_jspace);
        let Some(rest) = t.strip_prefix('[') else {
            return false;
        };
        let b = rest.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => {
                    i += 1;
                    if i < b.len() && is_escapable(b[i]) {
                        i += 1;
                    }
                }
                b']' => return b.get(i + 1) == Some(&b':'),
                b'[' => return false,
                _ => i += 1,
            }
        }
        false
    }

    /// Returns (ordered, marker or delimiter char, content column).
    fn parse_list(
        line: &[u8],
        marker_index: usize,
        marker_column: usize,
        in_paragraph: bool,
    ) -> Option<(bool, u8, usize)> {
        let c = line[marker_index];
        let (ordered, marker, starts_with_one, index_after_marker) = match c {
            b'-' | b'+' | b'*' => {
                if !is_space_tab_or_end(line, marker_index + 1) {
                    return None;
                }
                (false, c, true, marker_index + 1)
            }
            _ => {
                let mut digits = 0;
                let mut found = None;
                for (i, &b) in line.iter().enumerate().skip(marker_index) {
                    match b {
                        b'0'..=b'9' => {
                            digits += 1;
                            if digits > 9 {
                                return None;
                            }
                        }
                        b'.' | b')' => {
                            if digits >= 1 && is_space_tab_or_end(line, i + 1) {
                                let number: u32 = std::str::from_utf8(&line[marker_index..i])
                                    .ok()?
                                    .parse()
                                    .ok()?;
                                found = Some((true, b, number == 1, i + 1));
                            }
                            break;
                        }
                        _ => break,
                    }
                }
                found?
            }
        };
        let column_after_marker = marker_column + (index_after_marker - marker_index);
        let mut content_column = column_after_marker;
        let mut has_content = false;
        for &b in &line[index_after_marker..] {
            match b {
                b'\t' => content_column += 4 - content_column % 4,
                b' ' => content_column += 1,
                _ => {
                    has_content = true;
                    break;
                }
            }
        }
        if in_paragraph && ((ordered && !starts_with_one) || !has_content) {
            return None;
        }
        if !has_content || content_column - column_after_marker > 4 {
            content_column = column_after_marker + 1;
        }
        Some((ordered, marker, content_column))
    }

    /// Returns None if not an ATX heading, else the content range relative to `s`.
    #[allow(clippy::option_option)]
    fn atx_heading(s: &[u8]) -> Option<Option<(usize, usize)>> {
        let is_ws = |b: u8| matches!(b, b' ' | b'\t' | 0x0B | 0x0C);
        let level = s.iter().take_while(|&&b| b == b'#').count();
        if level == 0 || level > 6 {
            return None;
        }
        let mut i = level;
        if i == s.len() {
            return Some(None);
        }
        if s[i] != b' ' && s[i] != b'\t' {
            return None;
        }
        while i < s.len() && is_ws(s[i]) {
            i += 1;
        }
        let start = i;
        let mut end = start;
        let mut hash_can_end = true;
        while i < s.len() {
            match s[i] {
                b'#' => {
                    if hash_can_end {
                        while i < s.len() && s[i] == b'#' {
                            i += 1;
                        }
                        let ws_start = i;
                        while i < s.len() && is_ws(s[i]) {
                            i += 1;
                        }
                        if i < s.len() {
                            end = i;
                        }
                        hash_can_end = i > ws_start;
                    } else {
                        i += 1;
                        end = i;
                    }
                }
                b' ' | b'\t' => {
                    hash_can_end = true;
                    i += 1;
                }
                _ => {
                    hash_can_end = false;
                    i += 1;
                    end = i;
                }
            }
        }
        Some((end > start).then_some((start, end)))
    }

    fn is_setext_underline(s: &[u8]) -> bool {
        let c = s[0];
        if c != b'=' && c != b'-' {
            return false;
        }
        let after = s.iter().take_while(|&&b| b == c).count();
        skip_space_tab(s, after) >= s.len()
    }

    fn fence_opener(s: &[u8]) -> Option<(u8, usize)> {
        let mut backticks = 0;
        let mut tildes = 0;
        for &b in s {
            match b {
                b'`' => backticks += 1,
                b'~' => tildes += 1,
                _ => break,
            }
        }
        if backticks >= 3 && tildes == 0 {
            if s[backticks..].contains(&b'`') {
                return None;
            }
            Some((b'`', backticks))
        } else if tildes >= 3 && backticks == 0 {
            Some((b'~', tildes))
        } else {
            None
        }
    }

    fn is_thematic_break(s: &[u8]) -> bool {
        let (mut dashes, mut underscores, mut asterisks) = (0, 0, 0);
        for &b in s {
            match b {
                b'-' => dashes += 1,
                b'_' => underscores += 1,
                b'*' => asterisks += 1,
                b' ' | b'\t' => {}
                _ => return false,
            }
        }
        (dashes >= 3 && underscores == 0 && asterisks == 0)
            || (underscores >= 3 && dashes == 0 && asterisks == 0)
            || (asterisks >= 3 && dashes == 0 && underscores == 0)
    }

    fn parse_table_separator(s: &[u8]) -> Option<usize> {
        let mut columns = 0;
        let mut pipes = 0;
        let mut valid = false;
        let mut i = 0;
        while i < s.len() {
            match s[i] {
                b'|' => {
                    i += 1;
                    pipes += 1;
                    if pipes > 1 {
                        return None;
                    }
                    valid = true;
                }
                c @ (b'-' | b':') => {
                    if pipes == 0 && columns > 0 {
                        return None;
                    }
                    if c == b':' {
                        i += 1;
                    }
                    let dash_start = i;
                    while i < s.len() && s[i] == b'-' {
                        i += 1;
                    }
                    if i == dash_start {
                        return None;
                    }
                    if i < s.len() && s[i] == b':' {
                        i += 1;
                    }
                    columns += 1;
                    pipes = 0;
                }
                b' ' | b'\t' => i += 1,
                _ => return None,
            }
        }
        valid.then_some(columns)
    }

    /// Number of cells `TableBlockParser.split` finds in a row.
    fn table_cell_count(row: &[u8]) -> usize {
        let non_space = skip_space_tab(row, 0);
        let mut cell_start = non_space;
        let mut cell_end = row.len();
        if row.get(non_space) == Some(&b'|') {
            cell_start = non_space + 1;
            let mut i = row.len();
            while i > cell_start && (row[i - 1] == b' ' || row[i - 1] == b'\t') {
                i -= 1;
            }
            cell_end = i;
        }
        let mut cells = 0;
        let mut pending = false;
        let mut i = cell_start;
        while i < cell_end {
            match row[i] {
                b'\\' => {
                    if i + 1 < cell_end && row[i + 1] == b'|' {
                        i += 1;
                    }
                    pending = true;
                }
                b'|' => {
                    cells += 1;
                    pending = false;
                }
                _ => pending = true,
            }
            i += 1;
        }
        cells + usize::from(pending)
    }

    fn starts_with_ignore_case(s: &[u8], prefix: &str) -> bool {
        s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    }

    const BLOCK_TAGS: &[&str] = &[
        "address",
        "article",
        "aside",
        "base",
        "basefont",
        "blockquote",
        "body",
        "caption",
        "center",
        "col",
        "colgroup",
        "dd",
        "details",
        "dialog",
        "dir",
        "div",
        "dl",
        "dt",
        "fieldset",
        "figcaption",
        "figure",
        "footer",
        "form",
        "frame",
        "frameset",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "head",
        "header",
        "hr",
        "html",
        "iframe",
        "legend",
        "li",
        "link",
        "main",
        "menu",
        "menuitem",
        "nav",
        "noframes",
        "ol",
        "optgroup",
        "option",
        "p",
        "param",
        "search",
        "section",
        "summary",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "title",
        "tr",
        "track",
        "ul",
    ];

    fn html_block_opener(kind: u8, s: &[u8]) -> bool {
        match kind {
            1 => {
                let Some(rest) = s.strip_prefix(b"<") else {
                    return false;
                };
                ["script", "pre", "style", "textarea"].iter().any(|name| {
                    starts_with_ignore_case(rest, name)
                        && rest
                            .get(name.len())
                            .is_none_or(|&b| is_jspace_b(b) || b == b'>')
                })
            }
            2 => s.starts_with(b"<!--"),
            3 => s.starts_with(b"<?"),
            4 => s.starts_with(b"<!") && s.get(2).is_some_and(u8::is_ascii_uppercase),
            5 => s.starts_with(b"<![CDATA["),
            6 => {
                let Some(mut rest) = s.strip_prefix(b"<") else {
                    return false;
                };
                if let Some(r) = rest.strip_prefix(b"/") {
                    rest = r;
                }
                BLOCK_TAGS.iter().any(|name| {
                    if !starts_with_ignore_case(rest, name) {
                        return false;
                    }
                    let after = &rest[name.len()..];
                    after.is_empty()
                        || is_jspace_b(after[0])
                        || after.starts_with(b">")
                        || after.starts_with(b"/>")
                })
            }
            _ => {
                let end = html_open_tag_block(s).or_else(|| html_close_tag_block(s));
                end.is_some_and(|e| s[e..].iter().all(|&b| is_jspace_b(b)))
            }
        }
    }

    /// `<TAGNAME ATTRIBUTE* \s*/?>` from HtmlBlockParser; returns the match end.
    fn html_open_tag_block(s: &[u8]) -> Option<usize> {
        if s.first() != Some(&b'<') || !s.get(1).is_some_and(u8::is_ascii_alphabetic) {
            return None;
        }
        let mut i = 2;
        while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'-') {
            i += 1;
        }
        loop {
            let mut j = i;
            while j < s.len() && is_jspace_b(s[j]) {
                j += 1;
            }
            if j == i
                || !s
                    .get(j)
                    .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_' || b == b':')
            {
                break;
            }
            j += 1;
            while j < s.len()
                && (s[j].is_ascii_alphanumeric() || matches!(s[j], b'_' | b'.' | b':' | b'-'))
            {
                j += 1;
            }
            let mut k = j;
            while k < s.len() && is_jspace_b(s[k]) {
                k += 1;
            }
            if s.get(k) == Some(&b'=') {
                k += 1;
                while k < s.len() && is_jspace_b(s[k]) {
                    k += 1;
                }
                if let Some(e) = attribute_value(s, k) {
                    j = e;
                }
            }
            i = j;
        }
        while i < s.len() && is_jspace_b(s[i]) {
            i += 1;
        }
        if s.get(i) == Some(&b'/') {
            i += 1;
        }
        (s.get(i) == Some(&b'>')).then_some(i + 1)
    }

    fn attribute_value(s: &[u8], k: usize) -> Option<usize> {
        match s.get(k)? {
            &q @ (b'"' | b'\'') => s[k + 1..]
                .iter()
                .position(|&b| b == q)
                .map(|p| k + 1 + p + 1),
            _ => {
                let n = s[k..]
                    .iter()
                    .take_while(|&&b| {
                        !matches!(b, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`' | 0..=0x20)
                    })
                    .count();
                (n > 0).then_some(k + n)
            }
        }
    }

    /// `</TAGNAME\s*[>]`
    fn html_close_tag_block(s: &[u8]) -> Option<usize> {
        if !s.starts_with(b"</") || !s.get(2).is_some_and(u8::is_ascii_alphabetic) {
            return None;
        }
        let mut i = 3;
        while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'-') {
            i += 1;
        }
        while i < s.len() && is_jspace_b(s[i]) {
            i += 1;
        }
        (s.get(i) == Some(&b'>')).then_some(i + 1)
    }

    fn html_closer_found(kind: u8, content: &str) -> bool {
        match kind {
            1 => {
                let lower = content.to_ascii_lowercase();
                ["</script>", "</pre>", "</style>", "</textarea>"]
                    .iter()
                    .any(|c| lower.contains(c))
            }
            2 => content.contains("-->"),
            3 => content.contains("?>"),
            4 => content.contains('>'),
            5 => content.contains("]]>"),
            _ => false,
        }
    }

    // Inline parsing: only code spans matter, but autolinks, inline HTML, backslash escapes and
    // inline link destinations/titles can hide backticks, so those are scanned too.

    /// Returns the input ranges of the code spans in the given lines.
    fn code_spans(input: &str, lines: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut text = String::new();
        let mut map = Vec::new();
        for (n, &(s, e)) in lines.iter().enumerate() {
            if n > 0 {
                text.push('\n');
                map.push(lines[n - 1].1);
            }
            text.push_str(&input[s..e]);
            map.extend(s..e);
        }
        let t = text.as_bytes();
        let len = t.len();
        let mut spans = Vec::new();
        // (is image, allowed)
        let mut brackets: Vec<(bool, bool)> = Vec::new();
        let mut i = 0;
        while i < len {
            match t[i] {
                b'[' => {
                    brackets.push((false, true));
                    i += 1;
                }
                b'!' => {
                    if t.get(i + 1) == Some(&b'[') {
                        brackets.push((true, true));
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                b']' => {
                    i += 1;
                    if let Some(&(image, allowed)) = brackets.last() {
                        brackets.pop();
                        if allowed && let Some(end) = inline_destination_title(t, i) {
                            if !image {
                                for b in brackets.iter_mut().filter(|b| !b.0) {
                                    b.1 = false;
                                }
                            }
                            i = end;
                        }
                    }
                }
                b'\\' => {
                    i += 1;
                    if i < len && (t[i] == b'\n' || is_escapable(t[i])) {
                        i += 1;
                    }
                }
                b'`' => {
                    let start = i;
                    let open = t[i..].iter().take_while(|&&b| b == b'`').count();
                    let after_open = i + open;
                    let mut k = after_open;
                    i = after_open;
                    while let Some(off) = t[k..].iter().position(|&b| b == b'`') {
                        let p = k + off;
                        let run = t[p..].iter().take_while(|&&b| b == b'`').count();
                        if run == open {
                            spans.push((map[start], map[p + run - 1] + 1));
                            i = p + run;
                            break;
                        }
                        k = p + run;
                    }
                }
                b'<' => {
                    i = autolink(t, i)
                        .or_else(|| html_inline(t, i))
                        .unwrap_or(i + 1);
                }
                _ => i += 1,
            }
        }
        spans
    }

    fn is_escapable(b: u8) -> bool {
        b.is_ascii_punctuation()
    }

    fn skip_ws(t: &[u8], mut p: usize) -> (usize, usize) {
        let start = p;
        while p < t.len() && is_jspace_b(t[p]) {
            p += 1;
        }
        (p, p - start)
    }

    fn char_at(t: &[u8], p: usize) -> char {
        std::str::from_utf8(&t[p..t.len().min(p + 4)])
            .map_or_else(
                |e| std::str::from_utf8(&t[p..p + e.valid_up_to()]).unwrap_or(""),
                |s| s,
            )
            .chars()
            .next()
            .unwrap_or('\u{FFFD}')
    }

    /// Port of `parseInlineDestinationTitle`; `p` is just after `]`.
    fn inline_destination_title(t: &[u8], p: usize) -> Option<usize> {
        if t.get(p) != Some(&b'(') {
            return None;
        }
        let (mut p, _) = skip_ws(t, p + 1);
        if p >= t.len() {
            return None;
        }
        if t[p] == b'<' {
            p += 1;
            loop {
                match t.get(p)? {
                    b'\\' => {
                        p += 1;
                        if p < t.len() && is_escapable(t[p]) {
                            p += 1;
                        }
                    }
                    b'\n' | b'<' => return None,
                    b'>' => {
                        p += 1;
                        break;
                    }
                    _ => p += 1,
                }
            }
        } else {
            let mut parens = 0;
            let mut empty = true;
            while p < t.len() {
                match t[p] {
                    b' ' => {
                        if empty {
                            return None;
                        }
                        break;
                    }
                    b'\\' => {
                        p += 1;
                        if p < t.len() && is_escapable(t[p]) {
                            p += 1;
                        }
                    }
                    b'(' => {
                        parens += 1;
                        if parens > 32 {
                            return None;
                        }
                        p += 1;
                    }
                    b')' => {
                        if parens == 0 {
                            break;
                        }
                        parens -= 1;
                        p += 1;
                    }
                    _ => {
                        let c = char_at(t, p);
                        if c.is_control() {
                            if empty {
                                return None;
                            }
                            break;
                        }
                        p += c.len_utf8();
                    }
                }
                empty = false;
            }
        }
        let (mut p, ws) = skip_ws(t, p);
        if ws >= 1 {
            let end = match t.get(p) {
                Some(b'"') => Some(b'"'),
                Some(b'\'') => Some(b'\''),
                Some(b'(') => Some(b')'),
                _ => None,
            };
            if let Some(end) = end {
                p += 1;
                let mut ok = true;
                while p < t.len() {
                    let c = t[p];
                    if c == b'\\' {
                        p += 1;
                        if p < t.len() && is_escapable(t[p]) {
                            p += 1;
                        }
                    } else if c == end {
                        break;
                    } else if end == b')' && c == b'(' {
                        ok = false;
                        break;
                    } else {
                        p += 1;
                    }
                }
                if ok && p < t.len() {
                    p += 1;
                }
            }
            p = skip_ws(t, p).0;
        }
        (t.get(p) == Some(&b')')).then_some(p + 1)
    }

    fn autolink(t: &[u8], i: usize) -> Option<usize> {
        let start = i + 1;
        let off = t[start..].iter().position(|&b| b == b'>')?;
        if off == 0 {
            return None;
        }
        let content = &t[start..start + off];
        (is_uri(content) || is_email(content)).then_some(start + off + 1)
    }

    fn is_uri(s: &[u8]) -> bool {
        let Some(colon) = s.iter().position(|&b| b == b':') else {
            return false;
        };
        let scheme = &s[..colon];
        (2..=32).contains(&scheme.len())
            && scheme[0].is_ascii_alphabetic()
            && scheme
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
            && s[colon + 1..]
                .iter()
                .all(|&b| b > 0x20 && b != b'<' && b != b'>')
    }

    fn is_email(s: &[u8]) -> bool {
        let Some(at) = s.iter().position(|&b| b == b'@') else {
            return false;
        };
        let local_ok = at > 0
            && s[..at]
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b));
        local_ok
            && s[at + 1..].split(|&b| b == b'.').all(|label| {
                (1..=63).contains(&label.len())
                    && label[0].is_ascii_alphanumeric()
                    && label[label.len() - 1].is_ascii_alphanumeric()
                    && label
                        .iter()
                        .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
            })
    }

    /// Port of `HtmlInlineParser.tryParse`; `i` is at `<`.
    fn html_inline(t: &[u8], i: usize) -> Option<usize> {
        let mut p = i + 1;
        let c = *t.get(p)?;
        let ws = |p: &mut usize| {
            let (np, n) = skip_ws(t, *p);
            *p = np;
            n
        };
        let find = |p: &mut usize, c: u8| -> Option<usize> {
            let off = t[*p..].iter().position(|&b| b == c)?;
            *p += off;
            Some(off)
        };
        let attr_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b':';
        let attr_cont = |b: u8| attr_start(b) || b.is_ascii_digit() || b == b'.' || b == b'-';
        let tag_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        if c.is_ascii_alphabetic() {
            p += 1;
            while p < t.len() && tag_cont(t[p]) {
                p += 1;
            }
            let mut whitespace = ws(&mut p) >= 1;
            while whitespace && p < t.len() && attr_start(t[p]) {
                p += 1;
                while p < t.len() && attr_cont(t[p]) {
                    p += 1;
                }
                whitespace = ws(&mut p) >= 1;
                if t.get(p) == Some(&b'=') {
                    p += 1;
                    ws(&mut p);
                    match t.get(p) {
                        Some(&q @ (b'\'' | b'"')) => {
                            p += 1;
                            find(&mut p, q)?;
                            p += 1;
                        }
                        _ => {
                            let n = t[p..]
                                .iter()
                                .take_while(|&&b| {
                                    !matches!(
                                        b,
                                        b' ' | b'\t'
                                            | b'\n'
                                            | 0x0B
                                            | 0x0C
                                            | b'\r'
                                            | b'"'
                                            | b'\''
                                            | b'='
                                            | b'<'
                                            | b'>'
                                            | b'`'
                                    )
                                })
                                .count();
                            if n == 0 || p + n >= t.len() {
                                return None;
                            }
                            p += n;
                        }
                    }
                    whitespace = ws(&mut p) >= 1;
                }
            }
            if t.get(p) == Some(&b'/') {
                p += 1;
            }
            return (t.get(p) == Some(&b'>')).then_some(p + 1);
        }
        match c {
            b'/' => {
                p += 1;
                if !t.get(p).is_some_and(u8::is_ascii_alphabetic) {
                    return None;
                }
                while p < t.len() && tag_cont(t[p]) {
                    p += 1;
                }
                ws(&mut p);
                (t.get(p) == Some(&b'>')).then_some(p + 1)
            }
            b'?' => {
                p += 1;
                while find(&mut p, b'?')? > 0 {
                    p += 1;
                    if t.get(p) == Some(&b'>') {
                        return Some(p + 1);
                    }
                }
                None
            }
            b'!' => {
                p += 1;
                match *t.get(p)? {
                    b'-' => {
                        p += 1;
                        if t.get(p) != Some(&b'-') {
                            return None;
                        }
                        p += 1;
                        if t.get(p) == Some(&b'>') {
                            return Some(p + 1);
                        }
                        if t[p..].starts_with(b"->") {
                            return Some(p + 2);
                        }
                        while find(&mut p, b'-').is_some() {
                            if t[p..].starts_with(b"-->") {
                                return Some(p + 3);
                            }
                            p += 1;
                        }
                        None
                    }
                    b'[' => {
                        p += 1;
                        if !t[p..].starts_with(b"CDATA[") {
                            return None;
                        }
                        p += 6;
                        while find(&mut p, b']').is_some() {
                            if t[p..].starts_with(b"]]>") {
                                return Some(p + 3);
                            }
                            p += 1;
                        }
                        None
                    }
                    b if b.is_ascii_alphabetic() => {
                        while p < t.len() && t[p].is_ascii_alphabetic() {
                            p += 1;
                        }
                        if ws(&mut p) == 0 {
                            return None;
                        }
                        find(&mut p, b'>')?;
                        Some(p + 1)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    // Visitor (MarkdownPositions.TokenVisitor).

    struct Visitor<'p, 'a> {
        p: &'p Parser<'a>,
        positions: MdPositions,
    }

    impl Visitor<'_, '_> {
        fn add_last(&mut self, pos: usize, t: Token) {
            self.positions.entry(pos).or_default().push_back(t);
        }

        fn add_first(&mut self, pos: usize, t: Token) {
            self.positions.entry(pos).or_default().push_front(t);
        }

        fn start(&self, id: usize) -> Option<usize> {
            self.p.nodes[id].spans.first().map(|s| s.0)
        }

        fn end(&self, id: usize) -> Option<usize> {
            self.p.nodes[id].spans.last().map(|s| s.1)
        }

        fn add_span(&mut self, id: usize, open: Token, close: Token, start: usize) -> Option<()> {
            let end = self.end(id)?;
            self.add_last(start, open);
            self.add_first(end, close);
            Some(())
        }

        fn visit(&mut self, id: usize) -> Option<()> {
            let input = self.p.input;
            let node = &self.p.nodes[id];
            let mut already_visited_children = false;
            match &node.b {
                B::Heading { content } => {
                    let start = self.start(id)?;
                    let open = Token::new(K::HeaderOpen, "");
                    self.add_span(id, open, Token::new(K::HeaderClose, ""), start)?;
                    let lines: Vec<_> = content.iter().copied().collect();
                    self.visit_code_spans(&lines)?;
                }
                B::Paragraph { lines, .. } => {
                    let start = self.start(id)?;
                    let open = Token::new(K::ParagraphOpen, "");
                    self.add_span(id, open, Token::new(K::ParagraphClose, ""), start)?;
                    self.visit_code_spans(lines)?;
                }
                B::List { .. } => {
                    let start = self.start(id)?;
                    let open = Token::new(K::ListOpen, "");
                    self.add_span(id, open, Token::new(K::ListClose, ""), start)?;
                }
                B::ListItem { marker_indent, .. } => {
                    let start = self.start(id)? + marker_indent;
                    let marker = list_item_start(input.get(start..)?)?;
                    let open = Token::new(K::ListItemOpen, marker);
                    already_visited_children = self.visit_list_item_or_block_quote(
                        id,
                        start,
                        open,
                        Token::new(K::ListItemClose, ""),
                    )?;
                }
                B::BlockQuote => {
                    let from = self.start(id)?;
                    let start = from + input.get(from..)?.find('>')?;
                    let marker = if input[start..].starts_with("> ") {
                        "> "
                    } else {
                        ">"
                    };
                    let open = Token::new(K::MdBlockQuoteOpen, marker);
                    already_visited_children = self.visit_list_item_or_block_quote(
                        id,
                        start,
                        open,
                        Token::new(K::MdBlockQuoteClose, ""),
                    )?;
                }
                B::Fenced {
                    ch,
                    open_len,
                    close_len,
                    indent,
                    first_line,
                    other_lines,
                } => {
                    let start = self.start(id)? + indent;
                    let end = self.end(id)?;
                    let fence = |n: usize| String::from_utf8(vec![*ch; n]).unwrap();
                    let info = unescape_string(jtrim(first_line.as_deref().unwrap_or("")))?;
                    let token = Token {
                        k: K::MdFencedCode,
                        v: input.get(start..end)?.to_string(),
                        fence: Some(Box::new(super::Fence {
                            start: fence(*open_len) + &info,
                            end: fence(close_len.unwrap_or(*open_len)),
                            literal: other_lines.clone(),
                        })),
                    };
                    self.add_last(start, token);
                }
                B::Table { .. } => {
                    let start = self.start(id)?;
                    let end = self.end(id)?;
                    let token = Token::new(K::MdTable, input.get(start..end)?);
                    self.add_last(start, token);
                    already_visited_children = true;
                }
                B::Document | B::Html { .. } => {}
            }
            if !already_visited_children {
                for &child in &node.children {
                    self.visit(child)?;
                }
            }
            Some(())
        }

        fn visit_list_item_or_block_quote(
            &mut self,
            id: usize,
            start: usize,
            open: Token,
            close: Token,
        ) -> Option<bool> {
            self.add_span(id, open, close, start)?;
            let children = &self.p.nodes[id].children;
            if let Some(&first) = children.first()
                && let B::Paragraph { lines, .. } = &self.p.nodes[first].b
            {
                self.visit_code_spans(lines)?;
                for &sibling in &children[1..] {
                    self.visit(sibling)?;
                }
                return Some(true);
            }
            Some(false)
        }

        fn visit_code_spans(&mut self, lines: &[(usize, usize)]) -> Option<()> {
            let input = self.p.input.as_bytes();
            for (start, end) in code_spans(self.p.input, lines) {
                let count = input[start..].iter().take_while(|&&b| b == b'`').count();
                if count == 0 || (0..count).any(|i| input[end - 1 - i] != b'`') {
                    return None;
                }
                let backticks = "`".repeat(count);
                self.add_last(start, Token::new(K::MdCodeSpanStart, backticks.clone()));
                self.add_first(end - count, Token::new(K::MdCodeSpanEnd, backticks));
            }
            Some(())
        }
    }

    /// Group 1 of `(([-+*]|[0-9]+[.)])(?:\s|$))` with `lookingAt`.
    fn list_item_start(s: &str) -> Option<&str> {
        let b = s.as_bytes();
        let marker_len = match b.first()? {
            b'-' | b'+' | b'*' => 1,
            _ => {
                let digits = b.iter().take_while(|b| b.is_ascii_digit()).count();
                if digits == 0 || !matches!(b.get(digits), Some(b'.' | b')')) {
                    return None;
                }
                digits + 1
            }
        };
        let rest = &s[marker_len..];
        match rest.chars().next() {
            Some(c) if super::is_jspace(c) => Some(&s[..marker_len + 1]),
            None => Some(s),
            Some(c) if rest.len() == c.len_utf8() && super::is_line_terminator(c) => {
                Some(&s[..marker_len])
            }
            _ => None,
        }
    }

    /// Port of `Escaping.unescapeString` (backslash escapes and numeric entities). Returns None for
    /// named entities, which would need the HTML5 entity table.
    fn unescape_string(s: &str) -> Option<String> {
        let b = s.as_bytes();
        let mut out = String::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\\' && b.get(i + 1).is_some_and(u8::is_ascii_punctuation) {
                out.push(b[i + 1] as char);
                i += 2;
                continue;
            }
            if b[i] == b'&' {
                if let Some((len, decoded)) = numeric_entity(&b[i..]) {
                    out.push(decoded?);
                    i += len;
                    continue;
                }
                let name = b[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .count();
                if (2..=32).contains(&name)
                    && b[i + 1].is_ascii_alphabetic()
                    && b.get(i + 1 + name) == Some(&b';')
                {
                    // ponytail: only the common HTML5 named entities; others bail out.
                    out.push(match &s[i + 1..i + 1 + name] {
                        "amp" | "AMP" => '&',
                        "lt" | "LT" => '<',
                        "gt" | "GT" => '>',
                        "quot" | "QUOT" => '"',
                        "apos" => '\'',
                        "nbsp" => '\u{A0}',
                        _ => return None,
                    });
                    i += name + 2;
                    continue;
                }
            }
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
        Some(out)
    }

    /// `&#x[a-f0-9]{1,6};` or `&#[0-9]{1,7};` (case-insensitive): (match length, decoded char).
    /// The char is None if Java would produce a lone surrogate.
    fn numeric_entity(b: &[u8]) -> Option<(usize, Option<char>)> {
        let rest = b.strip_prefix(b"&#")?;
        let (hex, digits) = match rest.first()? {
            b'x' | b'X' => (true, &rest[1..]),
            _ => (false, rest),
        };
        let n = digits
            .iter()
            .take_while(|c| {
                if hex {
                    c.is_ascii_hexdigit()
                } else {
                    c.is_ascii_digit()
                }
            })
            .count();
        if n == 0 || n > if hex { 6 } else { 7 } || digits.get(n) != Some(&b';') {
            return None;
        }
        let value = u32::from_str_radix(
            std::str::from_utf8(&digits[..n]).ok()?,
            if hex { 16 } else { 10 },
        )
        .ok()?;
        let decoded = match value {
            0 => Some('\u{FFFD}'),
            0xD800..=0xDFFF => None,
            v => Some(char::from_u32(v).unwrap_or('\u{FFFD}')),
        };
        Some((2 + usize::from(hex) + n + 1, decoded))
    }
}
