// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.JavaCommentsHelper.

use crate::Options;
use crate::builder::reformat_parameter_comment;
use crate::doc::CommentRewriter;
use crate::input::Input;
use crate::text::{self, jlen};
use std::collections::HashSet;

pub struct CommentsHelper<'a> {
    pub input: &'a Input,
    pub line_separator: &'static str,
    pub options: &'a Options,
    pub markdown_javadoc_positions: HashSet<usize>,
}

impl CommentRewriter for CommentsHelper<'_> {
    fn rewrite(&self, t: usize, max_width: i32, column0: i32) -> String {
        let _ = max_width;
        let tok = &self.input.toks[t];
        if !tok.is_comment() {
            return tok.text.clone();
        }
        let column0 = column0.max(0) as usize;
        let mut txt = tok.text.clone();
        if tok.is_javadoc_comment() && self.options.format_javadoc {
            if txt.starts_with("///") {
                if self.markdown_javadoc_positions.contains(&tok.position) {
                    return crate::javadoc::format_javadoc(
                        &txt,
                        column0,
                        self.options.max_line_length,
                    );
                }
            } else {
                txt = crate::javadoc::format_javadoc(&txt, column0, self.options.max_line_length);
            }
        }
        let mut lines: Vec<String> = Vec::new();
        for line in text::lines_with_terminators(&txt) {
            if tok.is_slash_slash_comment() {
                lines.push(text::ws_trim(line).to_string());
            } else {
                lines.push(text::ws_trim_end(line).to_string());
            }
        }
        if tok.is_slash_slash_comment() {
            return self.indent_line_comments(tok.position, lines, column0);
        }
        if let Some(p) = reformat_parameter_comment(tok) {
            return p;
        }
        if javadoc_shaped(&lines) {
            self.indent_javadoc(&lines, column0)
        } else {
            self.preserve_indentation(&lines, column0)
        }
    }
}

impl CommentsHelper<'_> {
    fn indent_string(&self, n: usize) -> String {
        " ".repeat(n)
    }

    fn preserve_indentation(&self, lines: &[String], column0: usize) -> String {
        let mut b = String::new();
        let mut start_col: i64 = -1;
        for l in &lines[1..] {
            if let Some(idx) = l.find(|c: char| !text::is_whitespace(c)) {
                let idx = jlen(&l[..idx]) as i64;
                if start_col == -1 || idx < start_col {
                    start_col = idx;
                }
            }
        }
        b.push_str(&lines[0]);
        let indent = self.indent_string(column0);
        for l in &lines[1..] {
            b.push_str(self.line_separator);
            b.push_str(&indent);
            if jlen(l) as i64 >= start_col {
                // substring(startCol); startCol == -1 only when all trailing lines are blank,
                // and Java's substring(-1) would throw; blank lines are empty after trimming.
                let sc = start_col.max(0) as usize;
                b.push_str(&l[text::byte_index(l, sc)..]);
            } else {
                b.push_str(l);
            }
        }
        b
    }

    fn indent_line_comments(&self, position: usize, lines: Vec<String>, column0: usize) -> String {
        let lines = self.wrap_line_comments(position, lines, column0);
        let mut b = String::new();
        b.push_str(text::java_trim(&lines[0]));
        let indent = self.indent_string(column0);
        for l in &lines[1..] {
            b.push_str(self.line_separator);
            b.push_str(&indent);
            b.push_str(text::java_trim(l));
        }
        b
    }

    fn wrap_line_comments(
        &self,
        position: usize,
        lines: Vec<String>,
        column0: usize,
    ) -> Vec<String> {
        if self.markdown_javadoc_positions.contains(&position) {
            return lines;
        }
        let max = self.options.max_line_length;
        let mut result = Vec::new();
        for mut line in lines {
            // ^(//+)[^\s/]
            let slashes = line.bytes().take_while(|&b| b == b'/').count();
            if slashes >= 2 {
                if let Some(c) = line[slashes..].chars().next() {
                    if !is_regex_ws(c) && c != '/' && !no_space_prefix(&line) {
                        line = format!("{} {}", "/".repeat(slashes), &line[slashes..]);
                    }
                }
            }
            if line.starts_with("// MOE:") {
                result.push(line);
                continue;
            }
            while jlen(&line) + column0 > max {
                let mut idx = max as i64 - column0 as i64;
                let units: Vec<u16> = line.encode_utf16().collect();
                while idx >= 2 && !is_ws_unit(units[idx as usize]) {
                    idx -= 1;
                }
                if idx <= 2 {
                    break;
                }
                let bi = text::byte_index(&line, idx as usize);
                result.push(line[..bi].to_string());
                line = format!("//{}", &line[bi..]);
            }
            result.push(line);
        }
        result
    }

    fn indent_javadoc(&self, lines: &[String], column0: usize) -> String {
        let mut b = String::new();
        b.push_str(text::java_trim(&lines[0]));
        let indent = self.indent_string(column0 + 1);
        for l in &lines[1..] {
            b.push_str(self.line_separator);
            b.push_str(&indent);
            let l = text::java_trim(l);
            if !l.starts_with('*') {
                b.push_str("* ");
            }
            b.push_str(l);
        }
        b
    }
}

fn is_ws_unit(u: u16) -> bool {
    char::from_u32(u as u32).is_some_and(text::is_whitespace)
}

fn is_regex_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

/// ^//+(noinspection|\$NON-NLS-\d+\$)
fn no_space_prefix(line: &str) -> bool {
    let rest = line.trim_start_matches('/');
    if rest.starts_with("noinspection") {
        return true;
    }
    if let Some(r) = rest.strip_prefix("$NON-NLS-") {
        let digits = r.bytes().take_while(|b| b.is_ascii_digit()).count();
        return digits > 0 && r[digits..].starts_with('$');
    }
    false
}

fn javadoc_shaped(lines: &[String]) -> bool {
    let Some(first) = lines.first() else {
        return false;
    };
    let first = text::java_trim(first);
    if first.starts_with("/**") {
        return true;
    }
    if !first.starts_with("/*") {
        return false;
    }
    lines[1..]
        .iter()
        .all(|l| text::java_trim(l).starts_with('*'))
}
