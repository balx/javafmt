// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.Newlines and small Java string helpers.

//! Text utilities mirroring Java `String` semantics.
//!
//! Java strings are sequences of UTF-16 code units, and google-java-format measures widths with
//! `String.length()`. Internally we keep UTF-8 `&str` with byte offsets, and convert to UTF-16
//! lengths wherever a width or column is computed.

/// The UTF-16 length of `s`, i.e. Java's `String.length()`.
pub fn jlen(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().map(char::len_utf16).sum()
    }
}

/// Converts a UTF-16 index into `s` to a byte index (clamped to the string length).
pub fn byte_index(s: &str, utf16_index: usize) -> usize {
    if s.is_ascii() {
        return utf16_index.min(s.len());
    }
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= utf16_index {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// Returns the byte offset of the first line break in `s`, or `None`.
pub fn first_break(s: &str) -> Option<usize> {
    s.bytes().position(|b| b == b'\n' || b == b'\r')
}

/// The offset of the second line, i.e. just after the first line break (Newlines.firstBreak).
pub fn first_break_after(s: &str) -> Option<usize> {
    let i = first_break(s)?;
    Some(if s[i..].starts_with("\r\n") {
        i + 2
    } else {
        i + 1
    })
}

pub fn contains_breaks(s: &str) -> bool {
    first_break(s).is_some()
}

/// Number of line breaks (`\r\n`, `\n`, `\r`).
pub fn count_breaks(s: &str) -> usize {
    let b = s.as_bytes();
    let mut n = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' => {
                if i + 1 < b.len() && b[i + 1] == b'\n' {
                    i += 1;
                }
                n += 1;
            }
            b'\n' => n += 1,
            _ => {}
        }
        i += 1;
    }
    n
}

/// Byte offsets of the starts of lines, starting with 0 (Newlines.lineOffsetIterator).
pub fn line_offsets(s: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut v = vec![0];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' => {
                if i + 1 < b.len() && b[i + 1] == b'\n' {
                    i += 1;
                }
                v.push(i + 1);
            }
            b'\n' => v.push(i + 1),
            _ => {}
        }
        i += 1;
    }
    v
}

/// Lines including their terminators (Newlines.lineIterator).
pub fn lines_with_terminators(s: &str) -> Vec<&str> {
    let offs = line_offsets(s);
    let mut out = Vec::new();
    for (i, &start) in offs.iter().enumerate() {
        if start >= s.len() {
            break;
        }
        let end = offs.get(i + 1).copied().unwrap_or(s.len());
        out.push(&s[start..end]);
    }
    out
}

/// Byte offset of the start of the last line.
pub fn last_line_start(s: &str) -> usize {
    match s.rfind(['\n', '\r']) {
        Some(i) => i + 1,
        None => 0,
    }
}

pub fn is_newline(s: &str) -> bool {
    s == "\n" || s == "\r\n" || s == "\r"
}

/// Returns the line ending `s` ends with (Newlines.getLineEnding).
pub fn line_ending(s: &str) -> Option<&'static str> {
    if s.ends_with("\r\n") {
        Some("\r\n")
    } else if s.ends_with('\n') {
        Some("\n")
    } else if s.ends_with('\r') {
        Some("\r")
    } else {
        None
    }
}

/// Length of the line break at byte `i`, if any (Newlines.hasNewlineAt).
pub fn newline_at(s: &str, i: usize) -> Option<usize> {
    let b = s.as_bytes();
    if s.as_bytes()[i..].starts_with(b"\r\n") {
        Some(2)
    } else if i < b.len() && (b[i] == b'\n' || b[i] == b'\r') {
        Some(1)
    } else {
        None
    }
}

pub fn guess_line_separator(s: &str) -> &'static str {
    let b = s.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'\r' => {
                return if i + 1 < b.len() && b[i + 1] == b'\n' {
                    "\r\n"
                } else {
                    "\r"
                };
            }
            b'\n' => return "\n",
            _ => {}
        }
    }
    "\n"
}

pub fn is_line_start(s: &str, pos: usize) -> bool {
    pos == 0 || matches!(s.as_bytes()[pos - 1], b'\n' | b'\r')
}

/// Guava `CharMatcher.whitespace()`.
pub fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{0B}'
            | '\u{0C}'
            | '\r'
            | ' '
            | '\u{85}'
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

/// Java `Character.isWhitespace`.
pub fn is_java_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{1C}'..='\u{1F}'
    ) || (c.is_whitespace() && !matches!(c, '\u{A0}' | '\u{2007}' | '\u{202F}' | '\u{85}'))
}

/// Java `String.trim()`: strips chars <= ' ' from both ends.
pub fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// Guava `CharMatcher.whitespace().trimFrom`.
pub fn ws_trim(s: &str) -> &str {
    s.trim_matches(is_whitespace)
}

/// Guava `CharMatcher.whitespace().trimTrailingFrom`.
pub fn ws_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_whitespace)
}

pub fn is_java_identifier_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$' || is_currency(c) || is_letter_number(c)
}

pub fn is_java_identifier_part(c: char) -> bool {
    is_java_identifier_start(c)
        || c.is_numeric()
        || matches!(c, '\u{0}'..='\u{8}' | '\u{0E}'..='\u{1B}' | '\u{7F}'..='\u{9F}')
        || is_combining_mark(c)
}

fn is_currency(c: char) -> bool {
    matches!(c, '\u{A2}'..='\u{A5}' | '\u{20A0}'..='\u{20C0}')
}

fn is_letter_number(c: char) -> bool {
    matches!(c, '\u{16EE}'..='\u{16F0}' | '\u{2160}'..='\u{2188}' | '\u{3007}' | '\u{3021}'..='\u{3029}')
}

fn is_combining_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0489}' | '\u{0591}'..='\u{05BD}' | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{094F}' | '\u{200C}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}' | '\u{FE20}'..='\u{FE2F}')
}

/// The number of leading spaces as a string (JavaOutput.spaces).
pub fn spaces(n: i32) -> String {
    if n <= 0 {
        String::new()
    } else {
        " ".repeat(n as usize)
    }
}
