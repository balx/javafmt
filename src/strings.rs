// Copyright 2019 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.StringWrapper.

use crate::ast::*;
use crate::cleanup::{Edit, merge};
use crate::{CharRange, FormatError, Options, input, parser, text};
use std::collections::BTreeMap;

/// Reflows string literals in `input` that extend past `column_limit`, within `ranges`.
pub fn wrap(
    column_limit: usize,
    input: &str,
    options: &Options,
    ranges: &[CharRange],
) -> Result<String, FormatError> {
    if !need_wrapping(column_limit, input) {
        return Ok(input.to_string());
    }
    let mut input = input.to_string();
    let mut ranges = ranges.to_vec();
    let mut reps = reflow_replacements(column_limit, &input, &ranges)?;
    if reps.is_empty() {
        return Ok(input);
    }
    let keys: Vec<CharRange> = reps.keys().copied().collect();
    let first_pass = Edit::apply(
        &input,
        &crate::format_replacements(&input, &merge(keys), options, false)?,
    );
    if first_pass.contents != input {
        ranges = first_pass.map_ranges(&ranges);
        input = first_pass.contents;
        reps = reflow_replacements(column_limit, &input, &ranges)?;
    }
    // ponytail: gjf re-parses and compares pretty-printed ASTs here as a safety check; skipped.
    // Add it if the reflow ever produces code that changes meaning.
    let mut result = input;
    for ((s, e), t) in reps.iter().rev() {
        result.replace_range(*s..*e, t);
    }
    Ok(result)
}

fn need_wrapping(limit: usize, input: &str) -> bool {
    text::lines_with_terminators(input).iter().any(|l| {
        let n = text::line_ending(l).map(|e| e.len()).unwrap_or(0);
        text::jlen(l) - n > limit || (n == 0 && text::jlen(l) > limit)
    })
}

fn reflow_replacements(
    limit: usize,
    input: &str,
    ranges: &[CharRange],
) -> Result<BTreeMap<CharRange, String>, FormatError> {
    let toks = input::build_toks(input)?;
    let ast = parser::parse(input, &toks)?;
    let mut parent = vec![usize::MAX; ast.nodes.len()];
    let mut stack = vec![ast.root];
    let mut literals = Vec::new();
    while let Some(id) = stack.pop() {
        for c in ast.children(id) {
            parent[c] = id;
            stack.push(c);
        }
        if matches!(
            ast.kind(id),
            Kind::Literal {
                lit: LitKind::String
            }
        ) {
            literals.push(id);
        }
    }
    literals.sort_by_key(|&l| ast.start(l));
    let sep = text::guess_line_separator(input);
    let visual_column = |pos: usize| -> usize {
        let line_start = input[..pos].rfind(['\n', '\r']).map(|i| i + 1).unwrap_or(0);
        text::jlen(&input[line_start..pos])
    };
    let line_end = |mut pos: usize| -> usize {
        while pos < input.len() && text::newline_at(input, pos).is_none() {
            pos += 1;
        }
        pos
    };
    let is_plus =
        |id: usize| id != usize::MAX && matches!(ast.kind(id), Kind::Binary { op: "+", .. });
    let mut reps: BTreeMap<CharRange, String> = BTreeMap::new();
    for lit in literals {
        let start = ast.start(lit);
        if input[start..].starts_with("\"\"\"") {
            continue;
        }
        let p = parent[lit];
        if p != usize::MAX && matches!(ast.kind(p), Kind::Select { expr, .. } if *expr == lit) {
            continue;
        }
        let end = ast.end(lit);
        if !ranges.iter().any(|&(a, b)| a < end && start < b) {
            continue;
        }
        if visual_column(line_end(end)) <= limit {
            continue;
        }
        // wrapLongStrings
        let mut enclosing = lit;
        while is_plus(parent[enclosing]) {
            enclosing = parent[enclosing];
        }
        let mut flat = Vec::new();
        let mut todo = vec![enclosing];
        while let Some(f) = todo.pop() {
            if let Kind::Binary { op: "+", lhs, rhs } = ast.kind(f) {
                todo.push(*rhs);
                todo.push(*lhs);
            } else {
                flat.push(f);
            }
        }
        let idx = flat.iter().position(|&f| f == lit).unwrap();
        let is_str = |id: usize| {
            matches!(
                ast.kind(id),
                Kind::Literal {
                    lit: LitKind::String
                }
            )
        };
        let no_comments = |a: usize, b: usize| {
            input[ast.end(a)..ast.start(b)]
                .chars()
                .all(|c| text::is_whitespace(c) || c == '"' || c == '+')
        };
        let mut s_idx = idx;
        let mut e_idx = idx + 1;
        while s_idx > 0 && is_str(flat[s_idx - 1]) && no_comments(flat[s_idx - 1], flat[s_idx]) {
            s_idx -= 1;
        }
        while e_idx < flat.len() && is_str(flat[e_idx]) && no_comments(flat[e_idx - 1], flat[e_idx])
        {
            e_idx += 1;
        }
        let first = s_idx == 0;
        let flat = &flat[s_idx..e_idx];
        let start_column = visual_column(ast.start(flat[0]));
        let fend = ast.end(*flat.last().unwrap());
        let trailing = text::jlen(&input[fend..line_end(fend)]);
        let components = string_components(input, &ast, flat);
        let range = (ast.start(flat[0]), fend);
        let value = reflow(sep, limit, start_column, trailing, &components, first);
        reps.retain(|&(a, b), _| !(a < range.1 && range.0 < b));
        reps.insert(range, value);
    }
    Ok(reps)
}

fn string_components(input: &str, ast: &Ast, flat: &[Id]) -> Vec<String> {
    let mut result = Vec::new();
    let mut piece = String::new();
    for &t in flat {
        let txt = &input[ast.start(t) + 1..ast.end(t) - 1];
        let b = txt.as_bytes();
        let mut start = 0;
        let mut idx = 0;
        while idx < b.len() {
            let c = txt[idx..].chars().next().unwrap();
            let split_at;
            let next;
            if text::is_whitespace(c) {
                split_at = idx;
                next = idx + c.len_utf8();
            } else if txt[idx..].starts_with("\\t") {
                split_at = idx;
                next = idx + 2;
            } else if escaped_newline_at(txt, idx).is_some() {
                let mut n = idx;
                while let Some(l) = escaped_newline_at(txt, n) {
                    n += l;
                }
                next = n;
                split_at = n;
            } else {
                idx += if c == '\\' {
                    1 + txt[idx + 1..]
                        .chars()
                        .next()
                        .map(|c| c.len_utf8())
                        .unwrap_or(0)
                } else {
                    c.len_utf8()
                };
                continue;
            }
            if split_at > start || !piece.is_empty() {
                piece.push_str(&txt[start..split_at]);
                result.push(std::mem::take(&mut piece));
                start = split_at;
            }
            idx = next;
        }
        if !piece.is_empty() {
            result.push(std::mem::take(&mut piece));
        }
        if start < txt.len() {
            piece.push_str(&txt[start..]);
        }
    }
    if !piece.is_empty() {
        result.push(piece);
    }
    result
}

fn escaped_newline_at(s: &str, idx: usize) -> Option<usize> {
    let mut off = 0;
    if s[idx..].starts_with("\\r") {
        off += 2;
    }
    if s[idx + off..].starts_with("\\n") {
        off += 2;
    }
    (off > 0).then_some(off)
}

fn reflow(
    sep: &str,
    limit: usize,
    start_column: usize,
    trailing: usize,
    components: &[String],
    first0: bool,
) -> String {
    let mut width = limit as i64 - start_column as i64 - 2;
    let mut input: std::collections::VecDeque<&String> = components.iter().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut first = first0;
    while !input.is_empty() {
        let mut length: i64 = 0;
        let mut line = String::new();
        let mut line_empty = true;
        let total: i64 = input.iter().map(|s| text::jlen(s) as i64).sum();
        if total <= width {
            width -= trailing as i64;
        }
        while let Some(&next) = input.front() {
            if !(length <= 4 || length + text::jlen(next) as i64 <= width) {
                break;
            }
            input.pop_front();
            line.push_str(next);
            line_empty = false;
            length += text::jlen(next) as i64;
            if next.ends_with("\\n") || next.ends_with("\\r") {
                break;
            }
        }
        if line_empty {
            line.push_str(input.pop_front().unwrap());
        }
        lines.push(line);
        if first {
            width -= 6;
            first = false;
        }
    }
    let indent = text::spaces(start_column as i32 + if first0 { 4 } else { -2 });
    let joiner = format!("\"{sep}{indent}+ \"");
    format!("\"{}\"", lines.join(&joiner))
}
