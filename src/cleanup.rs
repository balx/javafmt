// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.{Edit, Cleanups, CleanupScanner, ModifierOrderer}.

use crate::ast::*;
use crate::input::{self, Input, Tok};
use crate::output::Replacement;
use crate::{CharRange, FormatError, Options, imports, parser, text};

/// The result of applying sorted, non-overlapping replacements (Edit).
#[derive(Debug, Clone)]
pub struct Edit {
    pub contents: String,
    /// (in_start, in_end, out_start, out_end)
    pub spans: Vec<(usize, usize, usize, usize)>,
}

impl Edit {
    pub fn apply(contents: &str, reps: &[Replacement]) -> Edit {
        let mut sb = String::with_capacity(contents.len());
        let mut spans = Vec::new();
        let mut cursor = 0;
        for r in reps {
            assert!(
                r.start >= cursor,
                "Replacements must be sorted and non-overlapping"
            );
            sb.push_str(&contents[cursor..r.start]);
            let out_start = sb.len();
            sb.push_str(&r.text);
            let out_end = sb.len();
            let old = &contents[r.start..r.end];
            let prefix = common_prefix(old, &r.text);
            let suffix = common_suffix(&old[prefix..], &r.text[prefix..]);
            if r.start + prefix < r.end - suffix || out_start + prefix < out_end - suffix {
                spans.push((
                    r.start + prefix,
                    r.end - suffix,
                    out_start + prefix,
                    out_end - suffix,
                ));
            }
            cursor = r.end;
        }
        sb.push_str(&contents[cursor..]);
        Edit {
            contents: sb,
            spans,
        }
    }

    pub fn map(&self, offset: usize) -> usize {
        let mut shift: i64 = 0;
        for &(in_start, in_end, _out_start, out_end) in &self.spans {
            if offset < in_start {
                return (offset as i64 + shift) as usize;
            }
            if offset < in_end {
                return ((offset as i64 + shift) as usize).min(out_end);
            }
            shift = out_end as i64 - in_end as i64;
        }
        (offset as i64 + shift) as usize
    }

    pub fn map_ranges(&self, ranges: &[CharRange]) -> Vec<CharRange> {
        let mut v = Vec::new();
        for &(s, e) in ranges {
            let (s, e) = (self.map(s), self.map(e));
            if s < e {
                v.push((s, e));
            }
        }
        merge(v)
    }
}

fn common_prefix(a: &str, b: &str) -> usize {
    let mut n = 0;
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            break;
        }
        n += x.len_utf8();
    }
    n
}

fn common_suffix(a: &str, b: &str) -> usize {
    let mut n = 0;
    for (x, y) in a.chars().rev().zip(b.chars().rev()) {
        if x != y {
            break;
        }
        n += x.len_utf8();
    }
    n
}

/// Merges overlapping or adjacent half-open ranges (Guava RangeSet).
pub fn merge(mut v: Vec<CharRange>) -> Vec<CharRange> {
    v.sort();
    let mut out: Vec<CharRange> = Vec::new();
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

pub struct Cleaned {
    pub contents: String,
    pub ranges: Vec<CharRange>,
}

/// Cleanups.apply.
pub fn apply(
    contents: &str,
    ranges: &[CharRange],
    options: &Options,
) -> Result<Cleaned, FormatError> {
    for &(s, e) in ranges {
        if e > contents.len() {
            return Err(FormatError::new(format!(
                "error: invalid offset ({}) or length ({}); offset + length ({}) > file length ({})",
                s,
                e - s,
                e,
                contents.len()
            )));
        }
    }
    let any = options.remove_unused_imports
        || options.cleanup
        || options.reorder_modifiers
        || options.sort_imports;
    if !any {
        return Ok(Cleaned {
            contents: contents.to_string(),
            ranges: ranges.to_vec(),
        });
    }
    let mut normalized = Vec::new();
    for &(s, e) in ranges {
        if s >= e && s < contents.len() {
            normalized.push((s, s + 1));
        } else if s < e {
            normalized.push((s, e));
        }
    }
    let mut cur = contents.to_string();
    let mut cur_ranges = merge(normalized);
    let step = |cur: &mut String, cur_ranges: &mut Vec<CharRange>, reps: Vec<Replacement>| {
        if reps.is_empty() {
            return;
        }
        let edit = Edit::apply(cur, &reps);
        let mut new_ranges = edit.map_ranges(cur_ranges);
        for &(_, _, out_start, out_end) in &edit.spans {
            let r = if out_start == out_end {
                deletion_reformat_range(&edit.contents, out_start)
            } else {
                (out_start, out_end)
            };
            if r.0 < r.1 {
                new_ranges.push(r);
            }
        }
        *cur = edit.contents;
        *cur_ranges = merge(new_ranges);
    };
    if options.remove_unused_imports {
        let reps = imports::find_unused_imports(&cur)?;
        step(&mut cur, &mut cur_ranges, reps);
    }
    if options.cleanup {
        let reps = scan_cleanups(&cur, &cur_ranges)?;
        step(&mut cur, &mut cur_ranges, reps);
    }
    if options.reorder_modifiers {
        let reps = find_modifier_replacements(&cur, &cur_ranges)?;
        step(&mut cur, &mut cur_ranges, reps);
    }
    if options.sort_imports {
        let reps = imports::find_import_order_replacements(&cur, options.style)?;
        step(&mut cur, &mut cur_ranges, reps);
    }
    if cur.is_empty() && !ranges.is_empty() {
        cur_ranges = vec![(0, 0)];
    }
    Ok(Cleaned {
        contents: cur,
        ranges: cur_ranges,
    })
}

fn deletion_reformat_range(contents: &str, pos: usize) -> CharRange {
    let b = contents.as_bytes();
    let mut start = pos;
    while start > 0 && is_ascii_ws(b[start - 1]) {
        start -= 1;
    }
    let mut end = pos;
    while end < b.len() && is_ascii_ws(b[end]) {
        end += 1;
    }
    if start == end {
        return (0, 0);
    }
    (start.saturating_sub(1), (end + 1).min(contents.len()))
}

fn is_ascii_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

// ---- ModifierOrderer ----

const MODIFIER_ORDER: &[&str] = &[
    "public",
    "protected",
    "private",
    "abstract",
    "default",
    "static",
    "sealed",
    "non-sealed",
    "final",
    "transient",
    "volatile",
    "synchronized",
    "native",
    "strictfp",
];

fn modifier_rank(s: &str) -> Option<usize> {
    MODIFIER_ORDER.iter().position(|m| *m == s)
}

struct ModTokens {
    tokens: Vec<usize>,
    modifier: Option<usize>,
}

pub fn find_modifier_replacements(
    contents: &str,
    ranges: &[CharRange],
) -> Result<Vec<Replacement>, FormatError> {
    let input = Input::new(contents)?;
    let token_ranges = crate::character_ranges_to_token_ranges(&input, ranges)?;
    let in_ranges = |k: i32| token_ranges.iter().any(|&(a, b)| a <= k && k < b);
    let tokens = &input.tokens;
    let tok_text = |t: usize| input.tok(t).text.as_str();
    let mut it = 0usize;
    let get = |it: &mut usize| -> ModTokens {
        let t = *it;
        *it += 1;
        if tok_text(t) != "non" {
            return ModTokens {
                tokens: vec![t],
                modifier: as_modifier(&input, t),
            };
        }
        if *it >= tokens.len() {
            return ModTokens {
                tokens: vec![t],
                modifier: None,
            };
        }
        let dash = *it;
        *it += 1;
        if tok_text(dash) != "-" || *it >= tokens.len() {
            return ModTokens {
                tokens: vec![t, dash],
                modifier: None,
            };
        }
        let last = *it;
        *it += 1;
        let m = as_modifier(&input, last).and_then(|m| {
            (MODIFIER_ORDER[m] == "sealed").then(|| modifier_rank("non-sealed").unwrap())
        });
        ModTokens {
            tokens: vec![t, dash, last],
            modifier: m,
        }
    };
    let mut reps = Vec::new();
    while it < tokens.len() {
        let first = get(&mut it);
        if first.modifier.is_none() || !first.tokens.iter().all(|&t| in_ranges(input.tok(t).index))
        {
            continue;
        }
        let begin = input.tok(first.tokens[0]).position;
        let mut group = vec![first];
        let mut end = 0;
        while it < tokens.len() {
            let m = get(&mut it);
            if m.modifier.is_none() {
                break;
            }
            let last = input.tok(*m.tokens.last().unwrap());
            end = last.position + last.text.len();
            group.push(m);
        }
        let ordered = group.windows(2).all(|w| w[0].modifier <= w[1].modifier);
        if !ordered {
            let mut sorted: Vec<usize> = group.iter().map(|m| m.modifier.unwrap()).collect();
            sorted.sort();
            let mut r = String::new();
            for i in 0..sorted.len() {
                if i > 0 {
                    for &t in &tokens[group[i].tokens[0]].before {
                        r.push_str(&input.toks[t].text);
                    }
                }
                r.push_str(MODIFIER_ORDER[sorted[i]]);
                if i < sorted.len() - 1 {
                    for &t in &tokens[*group[i].tokens.last().unwrap()].after {
                        r.push_str(&input.toks[t].text);
                    }
                }
            }
            reps.push(Replacement {
                start: begin,
                end,
                text: r,
            });
        }
    }
    Ok(reps)
}

fn as_modifier(input: &Input, token: usize) -> Option<usize> {
    let t = input.tok(token).text.as_str();
    if t == "non-sealed" {
        return None;
    }
    modifier_rank(t)
}

// ---- CleanupScanner ----

struct Scanner<'a> {
    contents: &'a str,
    ast: &'a Ast,
    toks: &'a [Tok],
    ranges: &'a [CharRange],
    deletions: Vec<CharRange>,
}

pub fn scan_cleanups(
    contents: &str,
    ranges: &[CharRange],
) -> Result<Vec<Replacement>, FormatError> {
    let toks = input::build_toks(contents)?;
    let ast = parser::parse(contents, &toks)?;
    let mut s = Scanner {
        contents,
        ast: &ast,
        toks: &toks,
        ranges,
        deletions: Vec::new(),
    };
    s.top_level_semicolons();
    s.scan(ast.root, None, None);
    if s.deletions.is_empty() {
        return Ok(Vec::new());
    }
    let dels = merge(std::mem::take(&mut s.deletions));
    let mut reps = Vec::new();
    for (ds, de) in dels {
        reps.push(Replacement {
            start: ds,
            end: de,
            text: separator(contents, ds, de).to_string(),
        });
    }
    verify_comments_preserved(&toks, contents, &reps)?;
    Ok(reps)
}

fn separator(contents: &str, start: usize, end: usize) -> &'static str {
    let before = contents[..start].chars().next_back();
    let after = contents[end..].chars().next();
    match (before, after) {
        (Some(b), Some(a))
            if text::is_java_identifier_part(b) && text::is_java_identifier_part(a) =>
        {
            " "
        }
        _ => "",
    }
}

fn verify_comments_preserved(
    old: &[Tok],
    contents: &str,
    reps: &[Replacement],
) -> Result<(), FormatError> {
    let mut sb = String::with_capacity(contents.len());
    let mut cursor = 0;
    for r in reps {
        sb.push_str(&contents[cursor..r.start]);
        sb.push_str(&r.text);
        cursor = r.end;
    }
    sb.push_str(&contents[cursor..]);
    let expected: Vec<&str> = old
        .iter()
        .filter(|t| t.is_comment())
        .map(|t| t.text.as_str())
        .collect();
    let new_toks = input::build_toks(&sb)?;
    let actual: Vec<&str> = new_toks
        .iter()
        .filter(|t| t.is_comment())
        .map(|t| t.text.as_str())
        .collect();
    if expected != actual {
        return Err(FormatError::new("error: cleanups modified comments"));
    }
    Ok(())
}

impl Scanner<'_> {
    fn in_range(&self, s: usize, e: usize) -> bool {
        self.ranges.iter().any(|&(a, b)| a < e && s < b)
    }

    fn span(&self, id: Id) -> CharRange {
        (self.ast.start(id), self.ast.end(id))
    }

    fn tok_index_at_or_after(&self, pos: usize) -> usize {
        self.toks.partition_point(|t| t.position < pos)
    }

    fn next_token_index(&self, start: usize) -> Option<usize> {
        (start..self.toks.len()).find(|&i| self.toks[i].is_token && !self.toks[i].text.is_empty())
    }

    fn has_comments_in_range(&self, s: usize, e: usize) -> bool {
        let mut i = self.tok_index_at_or_after(s);
        while i < self.toks.len() && self.toks[i].position < e {
            if self.toks[i].is_comment() {
                return true;
            }
            i += 1;
        }
        false
    }

    fn find_token_at_or_after(&self, s: usize, e: usize, text: &str) -> Option<usize> {
        let mut i = self.tok_index_at_or_after(s);
        while i < self.toks.len() && self.toks[i].position < e {
            if self.toks[i].is_token && self.toks[i].text == text {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    fn delete_redundant_semicolon(&mut self, semi: usize) {
        let b = self.contents.as_bytes();
        let mut start = semi;
        while start > 0 && (b[start - 1] == b' ' || b[start - 1] == b'\t') {
            start -= 1;
        }
        let mut line_begin = start;
        while !text::is_line_start(self.contents, line_begin) {
            line_begin -= 1;
        }
        let mut end = semi + 1;
        while end < b.len() && (b[end] == b' ' || b[end] == b'\t') {
            end += 1;
        }
        let nothing_before = start == line_begin || self.encloses(line_begin, start);
        if nothing_before && end < b.len() {
            if b[end] == b'\r' {
                end += 1;
                if end < b.len() && b[end] == b'\n' {
                    end += 1;
                }
            } else if b[end] == b'\n' {
                end += 1;
            }
        }
        self.deletions.push((start, end));
        self.deletions = merge(std::mem::take(&mut self.deletions));
    }

    fn encloses(&self, s: usize, e: usize) -> bool {
        self.deletions.iter().any(|&(a, b)| a <= s && e <= b)
    }

    fn delete_semicolons_in_gaps(&mut self, start: usize, end: usize, valid: Vec<CharRange>) {
        let valid = merge(valid);
        // complement within [start, end)
        let mut gaps = Vec::new();
        let mut cur = start;
        for (a, b) in valid {
            if b <= cur {
                continue;
            }
            if a > cur {
                gaps.push((cur, a.min(end)));
            }
            cur = cur.max(b);
            if cur >= end {
                break;
            }
        }
        if cur < end {
            gaps.push((cur, end));
        }
        for (gs, ge) in gaps {
            if gs >= ge {
                continue;
            }
            let mut i = self.tok_index_at_or_after(gs);
            let mut semis = Vec::new();
            while i < self.toks.len() && self.toks[i].position < ge {
                if self.toks[i].is_token && self.toks[i].text == ";" {
                    semis.push(self.toks[i].position);
                }
                i += 1;
            }
            for p in semis {
                if self.in_range(p, p + 1) {
                    self.delete_redundant_semicolon(p);
                }
            }
        }
    }

    fn top_level_semicolons(&mut self) {
        let Kind::CompilationUnit {
            pkg,
            imports,
            decls,
            module,
        } = self.ast.kind(self.ast.root)
        else {
            return;
        };
        let mut valid = Vec::new();
        if let Some(p) = pkg {
            valid.push(self.span(*p));
        }
        if let Some(m) = module {
            valid.push(self.span(*m));
        }
        for &i in imports {
            valid.push(self.span(i));
        }
        for &d in decls {
            match self.ast.kind(d) {
                Kind::Empty => {}
                Kind::Class(c) if c.implicit => {
                    for &m in &c.members {
                        valid.push(self.span(m));
                    }
                }
                _ => valid.push(self.span(d)),
            }
        }
        self.delete_semicolons_in_gaps(0, self.contents.len(), valid);
    }

    fn scan(&mut self, id: Id, parent: Option<Id>, grandparent: Option<Id>) {
        match self.ast.kind(id) {
            Kind::Class(c) => {
                if !c.implicit {
                    self.check_class_semicolons(id, parent, grandparent);
                }
            }
            Kind::Empty => {
                if let Some(p) = parent {
                    if matches!(self.ast.kind(p), Kind::Block { .. } | Kind::Case { .. }) {
                        let pos = self.ast.start(id);
                        if self.in_range(pos, pos + 1) {
                            self.delete_redundant_semicolon(pos);
                        }
                    }
                }
                return;
            }
            _ => {}
        }
        for c in self.ast.children(id) {
            self.scan(c, Some(id), parent);
        }
        match self.ast.kind(id) {
            Kind::Annotation { ty, args } if args.is_empty() => {
                let type_end = self.ast.end(*ty);
                let anno_end = self.ast.end(id);
                if type_end == 0
                    || anno_end <= type_end
                    || self.has_comments_in_range(type_end, anno_end)
                    || !self.in_range(type_end, anno_end)
                {
                    return;
                }
                self.deletions.push((type_end, anno_end));
                self.deletions = merge(std::mem::take(&mut self.deletions));
            }
            Kind::Lambda { params, .. } if params.len() == 1 => {
                let start = self.ast.start(id);
                let Some(lp) = self.next_token_index(self.tok_index_at_or_after(start)) else {
                    return;
                };
                if self.toks[lp].text != "(" {
                    return;
                }
                let Some(param) = self.next_token_index(lp + 1) else {
                    return;
                };
                let Some(rp) = self.next_token_index(param + 1) else {
                    return;
                };
                if self.toks[rp].text != ")" {
                    return;
                }
                let lstart = self.toks[lp].position;
                let rend = self.toks[rp].position + self.toks[rp].len();
                if !self.has_comments_in_range(lstart, rend) && self.in_range(lstart, rend) {
                    self.deletions.push((lstart, lstart + 1));
                    self.deletions.push((self.toks[rp].position, rend));
                    self.deletions = merge(std::mem::take(&mut self.deletions));
                }
            }
            _ => {}
        }
    }

    fn check_class_semicolons(&mut self, id: Id, parent: Option<Id>, grandparent: Option<Id>) {
        let c = self.ast.class(id);
        let mut class_start = self.ast.start(id);
        let class_end = self.ast.end(id);
        let mut spans = Vec::new();
        if let Some(p) = parent {
            if let Kind::NewClass { args, .. } = self.ast.kind(p) {
                for &a in args {
                    spans.push(self.span(a));
                }
                // javac starts an enum constant's class body at the constant's name.
                if let Some(gp) = grandparent {
                    if matches!(self.ast.kind(gp), Kind::Variable(v) if v.is_enum_constant) {
                        class_start = self.ast.start(p);
                    }
                }
            }
        }
        let mut last_enum_constant_end = class_start;
        let mut first_non_enum_member_start = class_end;
        for &m in &c.members {
            let (ms, me) = self.span(m);
            spans.push((ms, me));
            if c.kind == ClassKind::Enum {
                if matches!(self.ast.kind(m), Kind::Variable(v) if v.is_enum_constant) {
                    last_enum_constant_end = last_enum_constant_end.max(me);
                } else {
                    first_non_enum_member_start = first_non_enum_member_start.min(ms);
                }
            }
        }
        if c.kind == ClassKind::Enum && !spans.is_empty() {
            if let Some(i) = self.find_token_at_or_after(
                last_enum_constant_end,
                first_non_enum_member_start,
                ";",
            ) {
                let p = self.toks[i].position;
                spans.push((p, p + 1));
            }
        }
        self.delete_semicolons_in_gaps(class_start, class_end, spans);
    }
}
