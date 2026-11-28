// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.JavaOutput.

use crate::builder::BlankLine;
use crate::doc::{Action, Range, Tags};
use crate::input::{self, Input, range_is_empty};
use crate::text;
use std::collections::HashMap;

/// A replacement of `[start, end)` (byte offsets) with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

pub struct Output<'a> {
    line_separator: &'static str,
    input: &'a Input,
    blank_lines: HashMap<i32, BlankLine>,
    /// Merged closed ranges of tok indices.
    partial_format_ranges: Vec<(i32, i32)>,
    pub lines: Vec<String>,
    ranges: Vec<(i32, i32)>,
    k_n: i32,
    i_line: usize,
    last_k: i32,
    newlines_pending: usize,
    line_builder: String,
    spaces_pending: String,
}

impl<'a> Output<'a> {
    pub fn new(
        line_separator: &'static str,
        input: &'a Input,
        blank_lines: HashMap<i32, BlankLine>,
        partial: Vec<(i32, i32)>,
    ) -> Self {
        Output {
            line_separator,
            input,
            blank_lines,
            partial_format_ranges: merge_closed(partial),
            lines: Vec::new(),
            ranges: Vec::new(),
            k_n: input.k_n,
            i_line: 0,
            last_k: -1,
            newlines_pending: 0,
            line_builder: String::new(),
            spaces_pending: String::new(),
        }
    }

    pub fn replay(&mut self, actions: Vec<Action>, tags: &Tags) {
        if std::env::var_os("FGJF_DEBUG").is_some() {
            eprintln!("{:?}\n{:?}", actions, self.blank_lines);
        }
        for a in actions {
            match a {
                Action::Append(t, r) => self.append(&t, r, tags),
                Action::Newline(n) => self.append(&"\n".repeat(n), Range::EMPTY, tags),
                Action::IndentTo(n) => self.spaces_pending.push_str(&text::spaces(n)),
            }
        }
    }

    fn append(&mut self, txt: &str, range: Range, tags: &Tags) {
        if !range.is_empty() {
            let mut saw_newlines = false;
            let i_n = self.input.line_count;
            while self.i_line < i_n && {
                let r = self.input.get_ranges(self.i_line as i64);
                range_is_empty(r) || r.1 <= range.lo
            } {
                if range_is_empty(self.input.get_ranges(self.i_line as i64)) {
                    saw_newlines = true;
                }
                self.i_line += 1;
            }
            let wanted = self
                .blank_lines
                .get(&self.last_k)
                .and_then(|w| w.wanted(tags));
            let wanted = match self.blank_lines.get(&self.last_k) {
                Some(_) => wanted,
                None => Some(false),
            };
            if (saw_newlines && is_comment(txt)) || wanted.unwrap_or(saw_newlines) {
                self.newlines_pending += 1;
            }
        }
        if text::is_newline(txt) {
            if self.newlines_pending == 0 {
                self.newlines_pending += 1;
            }
            self.spaces_pending.clear();
        } else {
            let mut ranges_set = false;
            let b = txt.as_bytes();
            let mut i = 0;
            while i < b.len() {
                let c = b[i];
                match c {
                    b' ' => self.spaces_pending.push(' '),
                    b'\t' => self.spaces_pending.push('\t'),
                    b'\r' | b'\n' => {
                        if c == b'\r' && i + 1 < b.len() && b[i + 1] == b'\n' {
                            i += 1;
                        }
                        self.spaces_pending.clear();
                        self.newlines_pending += 1;
                    }
                    _ => {
                        while self.newlines_pending > 0 {
                            if !self.lines.is_empty() || !self.line_builder.is_empty() {
                                self.lines.push(std::mem::take(&mut self.line_builder));
                            }
                            self.line_builder.clear();
                            ranges_set = false;
                            self.newlines_pending -= 1;
                        }
                        if !self.spaces_pending.is_empty() {
                            self.line_builder.push_str(&self.spaces_pending);
                            self.spaces_pending.clear();
                        }
                        // Append the whole UTF-8 character.
                        let ch_len = utf8_len(c);
                        self.line_builder.push_str(&txt[i..i + ch_len]);
                        i += ch_len - 1;
                        if !range.is_empty() && !ranges_set {
                            let j = self.lines.len();
                            while self.ranges.len() <= j {
                                self.ranges.push(input::EMPTY);
                            }
                            self.ranges[j] = union(self.ranges[j], range);
                            ranges_set = true;
                        }
                    }
                }
                i += 1;
            }
        }
        if !range.is_empty() {
            self.last_k = range.hi;
        }
    }

    pub fn flush(&mut self) {
        let last = std::mem::take(&mut self.line_builder);
        if !last.chars().all(text::is_whitespace) {
            self.lines.push(last);
        }
        let j_n = self.lines.len();
        while self.ranges.len() < j_n {
            self.ranges.push(input::EMPTY);
        }
        self.ranges.push((self.k_n, self.k_n + 1));
    }

    fn get_ranges(&self, j: i64) -> (i32, i32) {
        if j >= 0 && (j as usize) < self.ranges.len() {
            self.ranges[j as usize]
        } else {
            input::EMPTY
        }
    }

    /// The whole formatted text (used when formatting everything).
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                s.push_str(self.line_separator);
            }
            s.push_str(l);
        }
        s
    }

    fn k_to_j(&self) -> HashMap<i32, (i64, i64)> {
        let mut map: HashMap<i32, (i64, i64)> = HashMap::new();
        let ij_n = self.lines.len();
        for ij in 0..=ij_n {
            let r = self.get_ranges(ij as i64);
            if range_is_empty(r) {
                continue;
            }
            for k in r.0..r.1 {
                let ij = ij as i64;
                map.entry(k)
                    .and_modify(|e| e.1 = ij + 1)
                    .or_insert((ij, ij + 1));
            }
        }
        map
    }

    /// Replacements to convert the input to the output in the given token ranges
    /// (JavaOutput.getFormatReplacements, without reindenting).
    pub fn format_replacements(
        &self,
        token_ranges: &[(i32, i32)],
        reindent: bool,
    ) -> Vec<Replacement> {
        let mut result = Vec::new();
        let k_to_j = self.k_to_j();
        let itext = &self.input.text;
        // Expand to breakable regions.
        let mut breakable: Vec<(i32, i32)> = Vec::new();
        for &(lo, hi) in token_ranges {
            let lo = lo.max(0);
            let hi = hi.min(self.input.k_n + 1);
            if lo >= hi {
                continue;
            }
            let (lo_tok, hi_tok) = (lo, hi - 1);
            let (Some(a), Some(b)) = (
                self.partial_containing(lo_tok),
                self.partial_containing(hi_tok),
            ) else {
                continue;
            };
            breakable.push((a.0, b.1 + 1));
        }
        let breakable = merge_half_open(breakable);
        for &(lo, hi) in &breakable {
            let start_tok = &self.input.toks[self.input.start_tok(self.input.token_for_k(lo))];
            let end_tok = &self.input.toks[self.input.end_tok(self.input.token_for_k(hi - 1))];
            let mut replacement = String::new();
            let mut replace_from = start_tok.position;
            while replace_from > 0 {
                let prev = itext[..replace_from].chars().next_back().unwrap();
                if !text::is_whitespace(prev) {
                    break;
                }
                replace_from -= prev.len_utf8();
            }
            let mut i = k_to_j[&start_tok.index].0;
            while i > 0 && self.lines[(i - 1) as usize].is_empty() {
                i -= 1;
            }
            let end_j = k_to_j[&end_tok.index].1;
            while i < end_j {
                if (i as usize) < self.lines.len() {
                    if i > 0 {
                        replacement.push_str(self.line_separator);
                    }
                    replacement.push_str(&self.lines[i as usize]);
                }
                i += 1;
            }
            let mut replace_to = (end_tok.position + end_tok.len()).min(itext.len());
            if end_tok.index == self.input.k_n - 1 {
                replace_to = itext.len();
            }
            let mut newline: Option<usize> = None;
            while replace_to < itext.len() {
                let next = itext[replace_to..].chars().next().unwrap();
                if !text::is_whitespace(next) {
                    break;
                }
                if let Some(n) = text::newline_at(itext, replace_to) {
                    newline = Some(replace_to);
                    replace_to += n;
                } else {
                    replace_to += next.len_utf8();
                }
            }
            if let Some(n) = newline {
                replace_to = n;
            }
            if newline.is_none() {
                replacement.push_str(self.line_separator);
            }
            while (i as usize) < self.lines.len() {
                let after = &self.lines[i as usize];
                match after.find(|c: char| !text::is_whitespace(c)) {
                    None => replacement.push_str(self.line_separator),
                    Some(idx) => {
                        if newline.is_none() {
                            replacement.push_str(&after[..idx]);
                        }
                        break;
                    }
                }
                i += 1;
            }
            result.push(Replacement {
                start: replace_from,
                end: replace_to,
                text: replacement,
            });
        }
        if reindent && !breakable.is_empty() {
            self.add_reindent_replacements(&breakable, &k_to_j, &mut result);
            result.sort_by_key(|r| r.start);
        }
        result
    }

    fn add_reindent_replacements(
        &self,
        breakable: &[(i32, i32)],
        k_to_j: &HashMap<i32, (i64, i64)>,
        result: &mut Vec<Replacement>,
    ) {
        let text = &self.input.text;
        let toks = &self.input.toks;
        // reindentChunks: (start tok, end tok) indices into toks
        let mut chunks: Vec<(usize, usize)> = Vec::new();
        for &(lo, hi) in &self.partial_format_ranges {
            if breakable.iter().any(|&(a, b)| a <= lo && lo < b) {
                continue;
            }
            let start_token = self.input.token_for_k(lo);
            let end_token = self.input.token_for_k(hi);
            for &t in &self.input.tokens[start_token].before {
                if toks[t].is_comment() {
                    chunks.push((t, t));
                }
            }
            let st = self.input.tokens[start_token].tok;
            if toks[st].index < self.input.k_n {
                chunks.push((st, self.input.end_tok(end_token)));
            }
        }
        let chunk_end = |c: (usize, usize)| (toks[c.1].position + toks[c.1].len()).min(text.len());
        // reindentGroups
        let mut groups: Vec<Vec<(usize, usize)>> = Vec::new();
        let mut group: Vec<(usize, usize)> = Vec::new();
        for c in chunks {
            if let Some(&last) = group.last() {
                if text::contains_breaks(
                    &text[chunk_end(last)..toks[c.0].position.max(chunk_end(last))],
                ) {
                    groups.push(std::mem::take(&mut group));
                }
            }
            group.push(c);
        }
        if !group.is_empty() {
            groups.push(group);
        }
        for g in groups {
            let ws_end = toks[g[0].0].position;
            let Some(ws_start) = line_indent_start(text, ws_end) else {
                continue;
            };
            let first_line_start = ws_end;
            let Some(mut out_indent) = self.output_indent(g[0].0, k_to_j) else {
                continue;
            };
            for c in &g[1..] {
                let p = toks[c.0].position;
                if text::contains_breaks(&text[first_line_start..p.max(first_line_start)]) {
                    break;
                }
                if let Some(ci) = self.output_indent(c.0, k_to_j) {
                    out_indent = out_indent.min(ci);
                }
            }
            let delta = out_indent as i64 - text::jlen(&text[ws_start..ws_end]) as i64;
            if delta == 0 {
                continue;
            }
            self.reindent_lines(ws_start, chunk_end(*g.last().unwrap()), delta, result);
        }
    }

    fn reindent_lines(&self, start: usize, end: usize, delta: i64, result: &mut Vec<Replacement>) {
        let text = &self.input.text;
        for off in text::line_offsets(&text[start..end]) {
            let pos = start + off;
            if pos >= end {
                break;
            }
            if pos > start && self.is_inside_multi_line_token(pos) {
                continue;
            }
            let b = text.as_bytes();
            let mut ws_end = pos;
            while ws_end < end && (b[ws_end] == b' ' || b[ws_end] == b'\t') {
                ws_end += 1;
            }
            if text::newline_at(text, ws_end).is_some() {
                continue;
            }
            let in_indent = text::jlen(&text[pos..ws_end]) as i64;
            let out = (in_indent + delta).max(0) as i32;
            let new_ws = text::spaces(out);
            if text[pos..ws_end] != new_ws {
                result.push(Replacement {
                    start: pos,
                    end: ws_end,
                    text: new_ws,
                });
            }
        }
    }

    fn is_inside_multi_line_token(&self, pos: usize) -> bool {
        let Some(t) = self.input.token_at(pos - 1) else {
            return false;
        };
        let real = self.input.tok(t);
        pos > real.position && pos < real.position + real.len()
    }

    fn output_indent(&self, tok: usize, k_to_j: &HashMap<i32, (i64, i64)>) -> Option<usize> {
        let k = self.input.toks[tok].index;
        let &(j, _) = k_to_j.get(&k)?;
        if j as usize >= self.lines.len() || self.get_ranges(j).0 != k {
            return None;
        }
        let line = &self.lines[j as usize];
        let idx = line.find(|c: char| !text::is_whitespace(c))?;
        Some(text::jlen(&line[..idx]))
    }

    fn partial_containing(&self, k: i32) -> Option<(i32, i32)> {
        self.partial_format_ranges
            .iter()
            .find(|&&(a, b)| a <= k && k <= b)
            .copied()
    }
}

fn line_indent_start(text: &str, pos: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut ws = pos;
    while ws > 0 && (b[ws - 1] == b' ' || b[ws - 1] == b'\t') {
        ws -= 1;
    }
    text::is_line_start(text, ws).then_some(ws)
}

fn utf8_len(first: u8) -> usize {
    match first {
        0..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

fn is_comment(t: &str) -> bool {
    t.starts_with("//") || t.starts_with("/*")
}

fn union(x: (i32, i32), y: Range) -> (i32, i32) {
    if range_is_empty(x) {
        (y.lo, y.hi)
    } else {
        (x.0.min(y.lo), x.1.max(y.hi))
    }
}

/// Merges closed integer ranges that overlap or touch (Guava RangeSet of closed ranges).
fn merge_closed(mut v: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    v.sort();
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (a, b) in v {
        if let Some(last) = out.last_mut() {
            if a <= last.1 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        out.push((a, b));
    }
    out
}

/// Merges half-open ranges that overlap or touch.
pub fn merge_half_open(mut v: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    v.sort();
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (a, b) in v {
        if let Some(last) = out.last_mut() {
            if a <= last.1 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        out.push((a, b));
    }
    out
}
