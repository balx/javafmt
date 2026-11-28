// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.JavaOutput.

use crate::builder::BlankLine;
use crate::doc::{Action, Range, Tags};
use crate::input::{Input, range_is_empty};
use crate::text;
use std::collections::HashMap;

pub struct Output<'a> {
    line_separator: &'static str,
    input: &'a Input,
    blank_lines: HashMap<i32, BlankLine>,
    pub lines: Vec<String>,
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
    ) -> Self {
        Output {
            line_separator,
            input,
            blank_lines,
            lines: Vec::new(),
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
