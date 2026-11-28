// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.JavaInput and InputOutput.

use crate::FormatError;
use crate::lexer::{self, RawKind};
use crate::text;
use std::collections::HashMap;

/// A token, comment, or whitespace in the input (JavaInput.Tok).
#[derive(Clone, Debug)]
pub struct Tok {
    /// Sequential index for tokens and comments, -1 for whitespace.
    pub index: i32,
    pub text: String,
    /// Byte offset in the input.
    pub position: usize,
    /// Column in UTF-16 units (with gjf's quirks for split operators).
    pub column: usize,
    pub is_token: bool,
}

impl Tok {
    pub fn len(&self) -> usize {
        self.text.len()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn is_newline(&self) -> bool {
        text::is_newline(&self.text)
    }
    pub fn is_slash_slash_comment(&self) -> bool {
        self.text.starts_with("//")
    }
    pub fn is_slash_star_comment(&self) -> bool {
        self.text.starts_with("/*")
    }
    pub fn is_javadoc_comment(&self) -> bool {
        let t = &self.text;
        ((t.starts_with("/**") && !t.starts_with("/***"))
            || (t.starts_with("///") && !t.starts_with("////")))
            && text::jlen(t) > 4
    }
    pub fn is_comment(&self) -> bool {
        self.is_slash_slash_comment() || self.is_slash_star_comment()
    }
}

/// A token with its associated non-tokens (JavaInput.Token). Indices refer to `Input::toks`.
#[derive(Clone, Debug)]
pub struct Token {
    pub tok: usize,
    pub before: Vec<usize>,
    pub after: Vec<usize>,
}

pub struct Input {
    pub text: String,
    pub toks: Vec<Tok>,
    pub tokens: Vec<Token>,
    /// The number of numbered toks, excluding EOF.
    pub k_n: i32,
    /// Tok index (k) to token index.
    k_to_token: Vec<usize>,
    /// Sorted (lo, hi inclusive, token index).
    position_token_map: Vec<(usize, usize, usize)>,
    position_to_column: HashMap<usize, usize>,
    /// For each input line, the range of tok indices on it.
    pub ranges: Vec<(i32, i32)>,
    pub line_count: usize,
    line_starts: Vec<usize>,
}

pub const EMPTY: (i32, i32) = (-1, -1);

pub fn range_is_empty(r: (i32, i32)) -> bool {
    r.0 >= r.1
}

/// Lexes `text` into toks (JavaInput.buildToks). Returns the toks and kN.
pub fn build_toks(src: &str) -> Result<Vec<Tok>, FormatError> {
    let raw = lexer::lex(src)?;
    let mut toks = Vec::with_capacity(raw.len() * 2);
    let mut k: i32 = 0;
    let mut char_i = 0usize;
    let mut column = 0usize;
    for t in &raw {
        let orig = &src[t.start..t.end];
        let mut extra_newline: Option<&str> = None;
        let mut strings: Vec<&str> = Vec::new();
        let is_token;
        let is_numbered;
        let mut orig_text = orig;
        match t.kind {
            RawKind::Whitespace => {
                is_token = false;
                is_numbered = false;
                for line in text::lines_with_terminators(orig) {
                    if let Some(nl) = text::line_ending(line) {
                        let sp = &line[..line.len() - nl.len()];
                        if !sp.is_empty() {
                            strings.push(sp);
                        }
                        strings.push(&line[line.len() - nl.len()..]);
                    } else if !line.is_empty() {
                        strings.push(line);
                    }
                }
            }
            RawKind::CharLit | RawKind::StringLit => {
                is_token = true;
                is_numbered = true;
                strings.push(orig);
            }
            RawKind::Comment => {
                if orig.starts_with("//") {
                    if let Some(nl) = text::line_ending(orig) {
                        extra_newline = Some(&orig[orig.len() - nl.len()..]);
                        orig_text = &orig[..orig.len() - nl.len()];
                    }
                }
                is_token = false;
                is_numbered = true;
                strings.push(orig_text);
            }
            RawKind::Ident | RawKind::Number => {
                is_token = true;
                is_numbered = true;
                strings.push(orig);
            }
            RawKind::Op => {
                is_token = true;
                is_numbered = true;
                for i in 0..orig.len() {
                    strings.push(&orig[i..i + 1]);
                }
            }
        }
        if strings.len() == 1 {
            toks.push(Tok {
                index: if is_numbered { k } else { -1 },
                text: orig_text.to_string(),
                position: char_i,
                column,
                is_token,
            });
            if is_numbered {
                k += 1;
            }
            char_i += orig_text.len();
            column = update_column(column, orig_text);
        } else {
            for s in strings {
                toks.push(Tok {
                    index: if is_numbered { k } else { -1 },
                    text: s.to_string(),
                    position: char_i,
                    column,
                    is_token,
                });
                if is_numbered {
                    k += 1;
                }
                char_i += s.len();
                column = update_column(column, orig_text);
            }
        }
        if let Some(nl) = extra_newline {
            toks.push(Tok {
                index: -1,
                text: nl.to_string(),
                position: char_i,
                column,
                is_token: false,
            });
            column = 0;
            char_i += nl.len();
        }
    }
    toks.push(Tok {
        index: k,
        text: String::new(),
        position: char_i,
        column,
        is_token: true,
    });
    Ok(toks)
}

fn update_column(column: usize, orig: &str) -> usize {
    let last = *text::line_offsets(orig).last().unwrap();
    if last > 0 {
        text::jlen(orig) - text::jlen(&orig[..last])
    } else {
        column + text::jlen(orig)
    }
}

fn is_param_comment(tok: &Tok) -> bool {
    // \/\*[A-Za-z0-9\s_\-]+=\s*\*\/
    let t = &tok.text;
    if !tok.is_slash_star_comment() || !t.ends_with("*/") || t.len() < 5 {
        return false;
    }
    let inner = &t[2..t.len() - 2];
    let Some(eq) = inner.rfind('=') else {
        return false;
    };
    let name = &inner[..eq];
    let rest = &inner[eq + 1..];
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || is_regex_space(c))
        && rest.chars().all(is_regex_space)
}

fn is_regex_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

fn build_tokens(toks: &[Tok]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let k_n = toks.len();
    let mut k = 0;
    let mut before: Vec<usize> = Vec::new();
    'outermost: while k < k_n {
        while !toks[k].is_token {
            let tok = &toks[k];
            before.push(k);
            k += 1;
            if is_param_comment(tok) {
                while toks[k].is_newline() {
                    k += 1;
                }
            }
        }
        let tok_i = k;
        k += 1;
        let tok_text = toks[tok_i].text.as_str();
        let mut after = Vec::new();
        while k < k_n && !toks[k].is_token {
            if toks[k].is_slash_star_comment() && matches!(tok_text, "(" | "<" | ".") {
                break;
            }
            if toks[k].is_javadoc_comment() && tok_text == ";" {
                break;
            }
            if is_param_comment(&toks[k]) {
                tokens.push(Token {
                    tok: tok_i,
                    before: std::mem::take(&mut before),
                    after,
                });
                before.push(k);
                k += 1;
                while toks[k].is_newline() {
                    k += 1;
                }
                continue 'outermost;
            }
            let non_token_after = k;
            k += 1;
            after.push(non_token_after);
            if text::contains_breaks(&toks[non_token_after].text) {
                break;
            }
        }
        tokens.push(Token {
            tok: tok_i,
            before: std::mem::take(&mut before),
            after,
        });
    }
    tokens
}

impl Input {
    pub fn new(src: &str) -> Result<Input, FormatError> {
        let toks = build_toks(src)?;
        let k_n = toks.last().unwrap().index;
        let tokens = build_tokens(&toks);
        let mut position_to_column = HashMap::with_capacity(toks.len());
        for t in &toks {
            position_to_column.insert(t.position, t.column);
        }
        let mut k_to_token = vec![0usize; (k_n + 1) as usize];
        let mut position_token_map = Vec::with_capacity(tokens.len());
        for (ti, token) in tokens.iter().enumerate() {
            for &i in token
                .before
                .iter()
                .chain(std::iter::once(&token.tok))
                .chain(token.after.iter())
            {
                if toks[i].index >= 0 {
                    k_to_token[toks[i].index as usize] = ti;
                }
            }
            let start = &toks[start_tok(&toks, token)];
            let end = &toks[end_tok(&toks, token)];
            let mut upper = end.position;
            if !end.text.is_empty() {
                upper += end.len() - 1;
            }
            position_token_map.push((start.position, upper, ti));
        }
        // computeRanges
        let mut ranges: Vec<(i32, i32)> = Vec::new();
        let mut line_i = 0usize;
        for t in &toks {
            let line0 = line_i;
            line_i += text::count_breaks(&t.text);
            if t.index >= 0 {
                for i in line0..=line_i {
                    add_to_ranges(&mut ranges, i, t.index);
                }
            }
        }
        let line_count = text::lines_with_terminators(src).len();
        Ok(Input {
            text: src.to_string(),
            toks,
            tokens,
            k_n,
            k_to_token,
            position_token_map,
            position_to_column,
            ranges,
            line_count,
            line_starts: text::line_offsets(src),
        })
    }

    pub fn tok(&self, token: usize) -> &Tok {
        &self.toks[self.tokens[token].tok]
    }

    /// The token whose span contains `position` (positionTokenMap.get).
    pub fn token_at(&self, position: usize) -> Option<usize> {
        let m = &self.position_token_map;
        let i = m.partition_point(|&(lo, _, _)| lo <= position);
        if i == 0 {
            return None;
        }
        let (lo, hi, t) = m[i - 1];
        (lo <= position && position <= hi).then_some(t)
    }

    /// Tokens whose spans intersect [lo, hi) (positionTokenMap.subRangeMap(...).values()).
    pub fn tokens_in(&self, lo: usize, hi: usize) -> Vec<usize> {
        self.position_token_map
            .iter()
            .filter(|&&(a, b, _)| a < hi && b >= lo)
            .map(|&(_, _, t)| t)
            .collect()
    }

    pub fn column_at(&self, position: usize) -> Option<usize> {
        self.position_to_column.get(&position).copied()
    }

    pub fn token_for_k(&self, k: i32) -> usize {
        self.k_to_token[k as usize]
    }

    pub fn get_ranges(&self, line: i64) -> (i32, i32) {
        if line >= 0 && (line as usize) < self.ranges.len() {
            self.ranges[line as usize]
        } else {
            EMPTY
        }
    }

    /// 1-based line number of a byte position.
    pub fn line_number(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= pos)
    }

    /// 1-based column of a byte position (javac LineMap semantics, expanding tabs to 8).
    pub fn column_number(&self, pos: usize) -> usize {
        let line_start = self.line_starts[self.line_number(pos) - 1];
        let mut col = 0;
        for c in self.text[line_start..pos.min(self.text.len())].chars() {
            if c == '\t' {
                col = (col / 8 * 8) + 8;
            } else {
                col += c.len_utf16();
            }
        }
        col + 1
    }

    pub fn start_tok(&self, token: usize) -> usize {
        start_tok(&self.toks, &self.tokens[token])
    }

    pub fn end_tok(&self, token: usize) -> usize {
        end_tok(&self.toks, &self.tokens[token])
    }
}

/// The earliest numbered tok in the token (JavaOutput.startTok).
pub fn start_tok(toks: &[Tok], token: &Token) -> usize {
    for &t in &token.before {
        if toks[t].index >= 0 {
            return t;
        }
    }
    token.tok
}

/// The last numbered tok in the token (JavaOutput.endTok).
pub fn end_tok(toks: &[Tok], token: &Token) -> usize {
    for &t in token.after.iter().rev() {
        if toks[t].index >= 0 {
            return t;
        }
    }
    token.tok
}

pub fn add_to_ranges(ranges: &mut Vec<(i32, i32)>, i: usize, k: i32) {
    while ranges.len() <= i {
        ranges.push(EMPTY);
    }
    let old = ranges[i];
    ranges[i] = (if range_is_empty(old) { k } else { old.0 }, k + 1);
}
