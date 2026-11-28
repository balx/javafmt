// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.layout.LayoutBuilder (and the bits of OpsBuilder it uses).

use crate::FormatError;
use crate::doc::{
    Break, BreakMode, Choice, Doc, Group, Indent, MAX_LINE_WIDTH, Range, TagId, Tags, TokDoc,
    total_width,
};
use crate::input::{Input, Tok};
use crate::text;
use std::collections::HashMap;
use std::rc::Rc;

/// OpsBuilder.BlankLineWanted.
#[derive(Clone, Debug)]
pub enum BlankLine {
    Yes,
    No,
    Preserve,
    Conditional(Vec<TagId>),
}

impl BlankLine {
    pub fn wanted(&self, tags: &Tags) -> Option<bool> {
        match self {
            BlankLine::Yes => Some(true),
            BlankLine::No => Some(false),
            BlankLine::Preserve => None,
            BlankLine::Conditional(ts) => {
                if ts.iter().any(|&t| tags.taken[t]) {
                    Some(true)
                } else {
                    None
                }
            }
        }
    }
    fn merge(self, other: BlankLine) -> BlankLine {
        match (self, other) {
            (BlankLine::Conditional(mut a), BlankLine::Conditional(b)) => {
                a.extend(b);
                BlankLine::Conditional(a)
            }
            (BlankLine::Conditional(_), o) => o,
            (s, _) => s,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HugRole {
    None,
    Huggable,
    Arguments,
}

#[derive(Clone, Debug)]
struct Open {
    indent: Indent,
    hugged_indent: Indent,
    hug_role: HugRole,
    hug_point: Option<u32>,
    fallback_if_flat_on_next_line: bool,
}

#[derive(Debug)]
enum Event {
    Open(Open),
    Close,
    LineBreak(BreakMode, &'static str, Indent, Option<TagId>),
    TokenOp {
        token: usize,
        real: bool,
        plus_indent_comments_before: Indent,
        break_and_indent_trailing_comment: Option<Indent>,
        lines: Option<Vec<String>>,
    },
    TokOp(usize),
    Space,
    HugPointOp(u32),
    FenceComments,
    HeaderStart,
    HeaderEnd,
}

pub struct LayoutBuilder<'a> {
    pub input: &'a Input,
    events: Vec<Event>,
    token_i: usize,
    input_position: i64,
    depth: i32,
    last_partial_format_boundary: i64,
    pub blank_lines: HashMap<i32, BlankLine>,
    /// Closed ranges of tok indices that can be formatted independently.
    pub partial_format_ranges: Vec<(i32, i32)>,
    pub tags: Tags,
    next_hug: u32,
    pub error: Option<FormatError>,
}

impl<'a> LayoutBuilder<'a> {
    pub fn new(input: &'a Input) -> Self {
        LayoutBuilder {
            input,
            events: Vec::new(),
            token_i: 0,
            input_position: i64::MIN,
            depth: 0,
            last_partial_format_boundary: -1,
            blank_lines: HashMap::new(),
            partial_format_ranges: Vec::new(),
            tags: Tags::default(),
            next_hug: 0,
            error: None,
        }
    }

    pub fn depth(&self) -> i32 {
        self.depth
    }

    fn fail(&mut self, msg: String) {
        if self.error.is_none() {
            let pos = if self.input_position < 0 {
                0
            } else {
                (self.input_position as usize).min(self.input.text.len())
            };
            self.error = Some(FormatError::at(&self.input.text, pos, &msg));
        }
    }

    pub fn check_closed(&mut self, previous: i32) {
        if self.depth != previous {
            let d = self.depth;
            self.fail(format!("saw {d} unclosed ops"));
        }
    }

    pub fn new_tag(&mut self) -> TagId {
        self.tags.new_tag()
    }

    pub fn sync(&mut self, input_position: usize) {
        let ip = input_position as i64;
        if ip > self.input_position {
            self.input_position = ip;
            if self.token_i < self.input.tokens.len()
                && input_position > self.input.tok(self.token_i).position
            {
                let t = self.input.tok(self.token_i).text.clone();
                self.token_i += 1;
                self.fail(format!("did not generate token \"{t}\""));
            }
        }
    }

    pub fn drain(&mut self) {
        let end = self.input.text.len() as i64 + 1;
        if self.input_position < end {
            while self.token_i < self.input.tokens.len()
                && (self.input.tok(self.token_i).position as i64) < end
            {
                let t = self.token_i;
                self.token_i += 1;
                self.events.push(Event::TokenOp {
                    token: t,
                    real: false,
                    plus_indent_comments_before: Indent::ZERO,
                    break_and_indent_trailing_comment: None,
                    lines: None,
                });
            }
        }
        self.input_position = end;
        self.check_closed(0);
    }

    pub fn open(&mut self, indent: Indent) {
        self.open_full(indent, Indent::ZERO, HugRole::None, None, true);
    }

    fn open_full(
        &mut self,
        indent: Indent,
        hugged: Indent,
        role: HugRole,
        hug_point: Option<u32>,
        fallback: bool,
    ) {
        self.depth += 1;
        self.events.push(Event::Open(Open {
            indent,
            hugged_indent: hugged,
            hug_role: role,
            hug_point,
            fallback_if_flat_on_next_line: fallback,
        }));
    }

    pub fn new_hug_point(&mut self) -> u32 {
        self.next_hug += 1;
        self.next_hug
    }

    pub fn hug_point(&mut self, p: u32) {
        self.events.push(Event::HugPointOp(p));
    }

    pub fn header_start(&mut self) {
        self.events.push(Event::HeaderStart);
    }

    pub fn header_end(&mut self) {
        self.events.push(Event::HeaderEnd);
    }

    pub fn open_huggable(
        &mut self,
        indent: Indent,
        hugged: Indent,
        hug_point: u32,
        fallback: bool,
    ) {
        self.open_full(indent, hugged, HugRole::Huggable, Some(hug_point), fallback);
    }

    pub fn open_hugged_arguments(&mut self) {
        self.open_full(Indent::ZERO, Indent::ZERO, HugRole::Arguments, None, true);
    }

    pub fn close(&mut self) {
        self.depth -= 1;
        assert!(self.depth >= 0, "unbalanced close");
        self.events.push(Event::Close);
    }

    pub fn peek_token(&self) -> Option<&'a str> {
        self.peek_token_at(0)
    }

    pub fn peek_token_at(&self, skip: usize) -> Option<&'a str> {
        let idx = self.token_i + skip;
        let input: &'a Input = self.input;
        if idx < input.tokens.len() {
            Some(input.tok(idx).text.as_str())
        } else {
            None
        }
    }

    pub fn peek_is(&self, s: &str) -> bool {
        self.peek_token() == Some(s)
    }

    /// The toks of upcoming tokens while `pred` holds (peekTokens).
    pub fn peek_tokens(
        &mut self,
        expected_start: usize,
        pred: impl Fn(&Tok) -> bool,
    ) -> Vec<&'a Tok> {
        let input: &'a Input = self.input;
        if self.token_i >= input.tokens.len() || input.tok(self.token_i).position != expected_start
        {
            self.fail(format!(
                "Expected the current token to be at position {expected_start}"
            ));
            return Vec::new();
        }
        let mut v = Vec::new();
        for t in self.token_i..input.tokens.len() {
            let tok = input.tok(t);
            if !pred(tok) {
                break;
            }
            v.push(tok);
        }
        v
    }

    /// The size (in UTF-16 units) of source spanned by tokens from `position`, incl. comments.
    pub fn actual_size(&self, position: usize, length: usize) -> i32 {
        let input = self.input;
        let Some(st) = input.token_at(position) else {
            return 0;
        };
        let start_token = &input.tokens[st];
        let mut start = input.toks[start_token.tok].position;
        for &t in &start_token.before {
            if input.toks[t].is_comment() {
                start = start.min(input.toks[t].position);
            }
        }
        let Some(et) = input.token_at(position + length - 1) else {
            return 0;
        };
        let end_token = &input.tokens[et];
        let et_tok = &input.toks[end_token.tok];
        let mut end = et_tok.position + et_tok.len();
        for &t in &end_token.after {
            if input.toks[t].is_comment() {
                end = end.max(input.toks[t].position + input.toks[t].len());
            }
        }
        if end <= start {
            return 0;
        }
        text::jlen(&input.text[start..end]) as i32
    }

    pub fn actual_start_column(&self, position: usize) -> usize {
        let input = self.input;
        let Some(st) = input.token_at(position) else {
            return position;
        };
        let start_token = &input.tokens[st];
        let mut start = input.toks[start_token.tok].position;
        let line0 = input.line_number(start);
        for &t in &start_token.before {
            let tok = &input.toks[t];
            if line0 != input.line_number(tok.position) {
                return start;
            }
            if tok.is_comment() {
                start = start.min(tok.position);
            }
        }
        start
    }

    pub fn guess_token(&mut self, token: &str) {
        self.token_full(token, false, Indent::ZERO, None, None);
    }

    pub fn token(&mut self, token: &str) {
        self.token_full(token, true, Indent::ZERO, None, None);
    }

    pub fn token_full(
        &mut self,
        token: &str,
        real: bool,
        plus_indent_comments_before: Indent,
        break_and_indent_trailing_comment: Option<Indent>,
        lines: Option<Vec<String>>,
    ) {
        if self.peek_token() == Some(token) {
            let t = self.token_i;
            self.token_i += 1;
            self.events.push(Event::TokenOp {
                token: t,
                real: true,
                plus_indent_comments_before,
                break_and_indent_trailing_comment,
                lines,
            });
        } else if real {
            let p = self.peek_token().unwrap_or("null").to_string();
            self.fail(format!("expected token: '{p}'; generated {token} instead"));
        }
    }

    pub fn multiline_token(&mut self, token: &str, lines: Vec<String>) {
        self.token_full(token, true, Indent::ZERO, None, Some(lines));
    }

    pub fn op(&mut self, op: &str) {
        for i in 0..op.len() {
            self.token(&op[i..i + 1]);
        }
    }

    pub fn space(&mut self) {
        self.events.push(Event::Space);
    }

    pub fn break_op(
        &mut self,
        mode: BreakMode,
        flat: &'static str,
        indent: Indent,
        tag: Option<TagId>,
    ) {
        self.events.push(Event::LineBreak(mode, flat, indent, tag));
    }

    pub fn break_unified(&mut self, flat: &'static str) {
        self.break_op(BreakMode::Unified, flat, Indent::ZERO, None);
    }

    pub fn break_indent(&mut self, indent: Indent) {
        self.break_op(BreakMode::Unified, "", indent, None);
    }

    pub fn break_to_fill(&mut self, flat: &'static str) {
        self.break_op(BreakMode::Fill, flat, Indent::ZERO, None);
    }

    pub fn forced_break(&mut self) {
        self.break_op(BreakMode::Forced, "", Indent::ZERO, None);
    }

    pub fn mark_for_partial_format(&mut self) {
        let ti = self.token_i as i64;
        if self.last_partial_format_boundary == -1 {
            self.last_partial_format_boundary = ti;
            return;
        }
        if ti == self.last_partial_format_boundary {
            return;
        }
        let start = self.last_partial_format_boundary as usize;
        let end = self.token_i - 1;
        let lo = self.input.toks[self.input.start_tok(start)].index;
        let hi = self.input.toks[self.input.end_tok(end)].index;
        self.partial_format_ranges.push((lo, hi));
        self.last_partial_format_boundary = ti;
    }

    pub fn blank_line(&mut self, k: i32, wanted: BlankLine) {
        match self.blank_lines.remove(&k) {
            Some(old) => {
                self.blank_lines.insert(k, old.merge(wanted));
            }
            None => {
                self.blank_lines.insert(k, wanted);
            }
        }
    }

    pub fn blank_line_wanted(&mut self, wanted: BlankLine) {
        let k = self.get_i(self.token_i);
        self.blank_line(k, wanted);
    }

    fn get_i(&self, token: usize) -> i32 {
        let input = self.input;
        let token = &input.tokens[token.min(input.tokens.len() - 1)];
        for &t in &token.before {
            if input.toks[t].index >= 0 {
                return input.toks[t].index;
            }
        }
        input.toks[token.tok].index
    }

    pub fn fence_comments(&mut self) {
        self.events.push(Event::FenceComments);
    }

    /// Converts the recorded events into a Doc tree.
    pub fn build(&mut self) -> Rc<Group> {
        self.mark_for_partial_format();
        let comment_events = self.comment_events();
        let events = std::mem::take(&mut self.events);
        let spliced = splice_events(events, comment_events);
        build_tree(spliced, self.input)
    }

    fn comment_events(&mut self) -> HashMap<usize, Vec<Event>> {
        let mut tok_events: HashMap<usize, Vec<Event>> = HashMap::new();
        let n = self.events.len();
        for i in 0..n {
            if let Event::TokenOp {
                token,
                real,
                plus_indent_comments_before,
                break_and_indent_trailing_comment,
                ..
            } = &self.events[i]
            {
                let (token, real) = (*token, *real);
                let pic = plus_indent_comments_before.clone();
                let bt = break_and_indent_trailing_comment.clone();
                let mut j = i;
                while j > 0 && matches!(self.events[j - 1], Event::Open(_)) {
                    j -= 1;
                }
                let mut k = i;
                while k + 1 < n && matches!(self.events[k + 1], Event::Close) {
                    k += 1;
                }
                let mut before = tok_events.remove(&j).unwrap_or_default();
                let mut after = tok_events.remove(&(k + 1)).unwrap_or_default();
                if real {
                    self.add_toks_before(token, &pic, &mut before);
                    add_toks_after(self.input, token, &bt, &mut after);
                } else {
                    add_imaginary_toks(self.input, token, &mut before, &mut after);
                }
                if j == k + 1 {
                    before.extend(after);
                    tok_events.insert(j, before);
                } else {
                    tok_events.insert(j, before);
                    tok_events.insert(k + 1, after);
                }
            }
        }
        tok_events
    }

    fn add_toks_before(&mut self, token: usize, pic: &Indent, out: &mut Vec<Event>) {
        let input = self.input;
        let tk = &input.tokens[token];
        let mut newlines = 0;
        let mut space = false;
        let mut last_was_comment = false;
        let mut allow_blank_after_last_comment = false;
        for &t in &tk.before {
            let tok = &input.toks[t];
            if tok.is_newline() {
                newlines += 1;
            } else if tok.is_comment() {
                out.push(Event::LineBreak(
                    if tok.is_slash_slash_comment() {
                        BreakMode::Forced
                    } else {
                        BreakMode::Unified
                    },
                    "",
                    pic.clone(),
                    None,
                ));
                out.push(Event::TokOp(t));
                if tok.is_slash_slash_comment() {
                    out.push(forced());
                }
                space = tok.is_slash_star_comment();
                newlines = 0;
                last_was_comment = true;
                if tok.is_javadoc_comment() {
                    out.push(forced());
                }
                allow_blank_after_last_comment = tok.is_slash_slash_comment()
                    || (tok.is_slash_star_comment() && !tok.is_javadoc_comment());
            }
        }
        if allow_blank_after_last_comment && newlines > 1 {
            let k = input.toks[tk.tok].index;
            self.blank_line(k, BlankLine::Yes);
        }
        if last_was_comment && newlines > 0 {
            out.push(forced());
        } else if space {
            out.push(Event::Space);
        }
    }
}

fn forced() -> Event {
    Event::LineBreak(BreakMode::Forced, "", Indent::ZERO, None)
}

fn add_toks_after(input: &Input, token: usize, bt: &Option<Indent>, out: &mut Vec<Event>) {
    for &t in &input.tokens[token].after {
        let tok = &input.toks[t];
        if !tok.is_comment() {
            continue;
        }
        let break_after = tok.is_javadoc_comment() || (tok.is_slash_star_comment() && bt.is_some());
        out.push(if break_after {
            Event::LineBreak(
                BreakMode::Forced,
                "",
                bt.clone().unwrap_or(Indent::ZERO),
                None,
            )
        } else {
            Event::Space
        });
        out.push(Event::TokOp(t));
        if break_after || tok.is_slash_slash_comment() {
            out.push(forced());
        }
    }
}

fn add_imaginary_toks(
    input: &Input,
    token: usize,
    before: &mut Vec<Event>,
    after: &mut Vec<Event>,
) {
    let mut newlines = 0;
    let mut last_was_comment = false;
    let tk = &input.tokens[token];
    for &t in &tk.before {
        let tok = &input.toks[t];
        if tok.is_newline() {
            newlines += 1;
        } else if tok.is_comment() {
            newlines = 0;
            last_was_comment = true;
        }
        if last_was_comment && newlines > 0 {
            before.push(forced());
        }
        before.push(Event::TokOp(t));
    }
    for &t in &tk.after {
        after.push(Event::TokOp(t));
    }
}

fn is_forced_break(ev: &Event) -> bool {
    matches!(ev, Event::LineBreak(BreakMode::Forced, ..))
}

fn is_space_like(ev: &Event) -> bool {
    match ev {
        Event::Space => true,
        Event::LineBreak(_, flat, indent, _) => *indent == Indent::Const(0) && *flat == " ",
        _ => false,
    }
}

fn add_suppressing_spaces(
    to_add: Vec<Event>,
    mut after_forced: bool,
    out: &mut Vec<Event>,
) -> bool {
    for ev in to_add {
        if !(after_forced && matches!(ev, Event::Space)) {
            after_forced = is_forced_break(&ev);
            out.push(ev);
        }
    }
    after_forced
}

fn splice_events(events: Vec<Event>, mut tok_events: HashMap<usize, Vec<Event>>) -> Vec<Event> {
    let mut result = Vec::with_capacity(events.len() * 2);
    let mut after_forced = false;
    let n = events.len();
    for (i, ev) in events.into_iter().enumerate() {
        if let Some(te) = tok_events.remove(&i) {
            after_forced = add_suppressing_spaces(te, after_forced, &mut result);
        }
        if after_forced && is_space_like(&ev) {
            continue;
        }
        let neutral = matches!(
            ev,
            Event::Open(_)
                | Event::HugPointOp(_)
                | Event::FenceComments
                | Event::HeaderStart
                | Event::HeaderEnd
        );
        let forced = is_forced_break(&ev);
        result.push(ev);
        if !neutral {
            after_forced = forced;
        }
    }
    if let Some(te) = tok_events.remove(&n) {
        add_suppressing_spaces(te, after_forced, &mut result);
    }
    result
}

enum Item {
    Doc(Doc),
    Level(LevelBuilder),
}

struct LevelBuilder {
    open: Open,
    items: Vec<Item>,
}

impl LevelBuilder {
    fn build(self) -> Doc {
        if self.open.hug_role == HugRole::Huggable {
            self.build_huggable()
        } else {
            Doc::Group(Rc::new(Group::new(
                self.open.indent.clone(),
                self.build_items(),
            )))
        }
    }

    fn build_items(self) -> Vec<Doc> {
        self.items
            .into_iter()
            .map(|i| match i {
                Item::Doc(d) => d,
                Item::Level(l) => l.build(),
            })
            .collect()
    }

    fn build_huggable(self) -> Doc {
        let mut fallback = Vec::new();
        let mut preferred = Vec::new();
        let mut can_hug = true;
        let open = self.open.clone();
        for item in self.items {
            let (flattened, fallback_doc): (Vec<Doc>, Doc) = match item {
                Item::Level(lb) if lb.open.hug_role == HugRole::Arguments => {
                    let indent = lb.open.indent.clone();
                    let flattened = lb.build_items();
                    let fb = Doc::Group(Rc::new(Group::new(indent, flattened.clone())));
                    (flattened, fb)
                }
                Item::Level(lb) => {
                    let d = lb.build();
                    (vec![d.clone()], d)
                }
                Item::Doc(d) => (vec![d.clone()], d),
            };
            fallback.push(fallback_doc);
            for doc in flattened {
                if let Doc::Break(b) = &doc {
                    can_hug &= b.mode != BreakMode::Forced;
                    preferred.push(Doc::Text(b.flat.clone(), Range::EMPTY));
                } else {
                    preferred.push(doc);
                }
            }
        }
        let fallback_group = Rc::new(Group::new(open.indent.clone(), fallback));
        let preferred_group = Rc::new(Group::new(open.hugged_indent.clone(), preferred));
        let prefix_width = if can_hug {
            width_before_group(&preferred_group, open.hug_point.unwrap())
        } else {
            -1
        };
        if prefix_width < 0 {
            return Doc::Group(fallback_group);
        }
        Doc::Choice(Rc::new(Choice {
            preferred: preferred_group,
            prefix_width,
            fallback: fallback_group,
            fallback_if_flat_on_next_line: open.fallback_if_flat_on_next_line,
        }))
    }
}

fn width_before_group(g: &Group, marker: u32) -> i32 {
    let mut width = 0;
    for child in &g.docs {
        let before = width_before(child, marker);
        if before >= 0 {
            return (width + before).min(MAX_LINE_WIDTH);
        }
        width += child.width();
        if width >= MAX_LINE_WIDTH {
            return -1;
        }
    }
    -1
}

fn width_before(doc: &Doc, marker: u32) -> i32 {
    match doc {
        Doc::HugMarker(m) if *m == marker => 0,
        Doc::Group(g) => width_before_group(g, marker),
        Doc::Choice(c) => width_before_group(&c.fallback, marker),
        _ => -1,
    }
}

/// Builds the flat text and width of a comment/whitespace tok (Doc.Tok).
pub fn tok_doc(input: &Input, t: usize) -> Doc {
    let tok = &input.toks[t];
    let flat = tok_flat(tok);
    let width = match text::first_break_after(&tok.text) {
        None => text::jlen(&flat) as i32,
        Some(idx) => {
            if tok.is_comment() {
                text::jlen(&tok.text[..idx]) as i32
            } else {
                MAX_LINE_WIDTH
            }
        }
    };
    Doc::Tok(Rc::new(TokDoc {
        tok: t,
        range: Range::single(tok.index),
        flat,
        width,
    }))
}

fn tok_flat(tok: &Tok) -> String {
    if tok.is_slash_slash_comment() && !tok.text.starts_with("// ") {
        return format!("// {}", &tok.text[2..]);
    }
    reformat_parameter_comment(tok).unwrap_or_else(|| tok.text.clone())
}

/// CommentsHelper.reformatParameterComment: `/*foo=*/` -> `/* foo= */`.
pub fn reformat_parameter_comment(tok: &Tok) -> Option<String> {
    if !tok.is_slash_star_comment() {
        return None;
    }
    let t = tok.text.as_str();
    let inner = t.strip_prefix("/*")?.strip_suffix("*/")?;
    let inner = inner.trim_start_matches(is_regex_ws);
    let inner = inner.strip_suffix(|_: char| false).unwrap_or(inner);
    // name followed by optional "...", then \s*=\s*
    let mut chars = inner.char_indices();
    let (_, c0) = chars.next()?;
    if !text::is_java_identifier_start(c0) {
        return None;
    }
    let mut end = c0.len_utf8();
    for (i, c) in chars {
        if text::is_java_identifier_part(c) {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    let mut name = &inner[..end];
    let mut rest = &inner[end..];
    if let Some(r) = rest.strip_prefix("...") {
        name = &inner[..end + 3];
        rest = r;
    }
    let rest = rest.trim_start_matches(is_regex_ws);
    let rest = rest.strip_prefix('=')?;
    if !rest.chars().all(is_regex_ws) {
        return None;
    }
    Some(format!("/* {name}= */"))
}

fn is_regex_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

fn build_tree(events: Vec<Event>, input: &Input) -> Rc<Group> {
    let base_open = Open {
        indent: Indent::ZERO,
        hugged_indent: Indent::ZERO,
        hug_role: HugRole::None,
        hug_point: None,
        fallback_if_flat_on_next_line: true,
    };
    let mut stack: Vec<LevelBuilder> = vec![LevelBuilder {
        open: base_open,
        items: Vec::new(),
    }];
    // The level that non-break docs are appended to: the level of the most recent break. We track
    // it as a path of item indices from the base, since levels are owned by the stack.
    // `append_depth` is the stack depth of that level while it is open; once it closes, docs go
    // to the closed level which is stored as the last item of its parent.
    let mut append: AppendTarget = AppendTarget::Open(0);
    for ev in events {
        match ev {
            Event::Open(o) => stack.push(LevelBuilder {
                open: o,
                items: Vec::new(),
            }),
            Event::Close => {
                let top = stack.pop().unwrap();
                let parent_depth = stack.len() - 1;
                let parent = stack.last_mut().unwrap();
                parent.items.push(Item::Level(top));
                // If docs were being appended to the closed level, keep appending to it.
                if let AppendTarget::Open(d) = append {
                    if d == parent_depth + 1 {
                        append = AppendTarget::Closed(vec![parent_depth, parent.items.len() - 1]);
                    }
                } else if let AppendTarget::Closed(path) = &append {
                    // A closed level nested in the level being closed stays reachable through it.
                    if path[0] == parent_depth + 1 {
                        let mut p = vec![parent_depth, parent.items.len() - 1];
                        p.extend_from_slice(&path[1..]);
                        append = AppendTarget::Closed(p);
                    }
                }
            }
            Event::LineBreak(mode, flat, indent, tag) => {
                append = AppendTarget::Open(stack.len() - 1);
                stack
                    .last_mut()
                    .unwrap()
                    .items
                    .push(Item::Doc(Doc::Break(Rc::new(Break {
                        mode,
                        flat: Rc::from(flat),
                        indent,
                        tag,
                    }))));
            }
            Event::TokenOp { token, lines, .. } => {
                let tok = input.tok(token);
                let range = Range::single(tok.index);
                let d = match lines {
                    Some(l) => Doc::Lines(Rc::new(l), range),
                    None => Doc::Text(Rc::from(tok.text.as_str()), range),
                };
                append_to(&mut stack, &append, d);
            }
            Event::TokOp(t) => append_to(&mut stack, &append, tok_doc(input, t)),
            Event::HugPointOp(p) => append_to(&mut stack, &append, Doc::HugMarker(p)),
            Event::FenceComments => {}
            Event::HeaderStart => stack
                .last_mut()
                .unwrap()
                .items
                .push(Item::Doc(Doc::HeaderStart)),
            Event::HeaderEnd => stack
                .last_mut()
                .unwrap()
                .items
                .push(Item::Doc(Doc::HeaderEnd)),
            Event::Space => append_to(&mut stack, &append, Doc::Space),
        }
    }
    let base = stack.pop().unwrap();
    let docs = base.build_items();
    let _ = total_width;
    Rc::new(Group::new(Indent::ZERO, docs))
}

enum AppendTarget {
    /// An open level at the given stack depth.
    Open(usize),
    /// A closed level: stack depth of an open ancestor, then item indices down to the level.
    Closed(Vec<usize>),
}

fn append_to(stack: &mut [LevelBuilder], target: &AppendTarget, d: Doc) {
    match target {
        AppendTarget::Open(depth) => stack[*depth].items.push(Item::Doc(d)),
        AppendTarget::Closed(path) => {
            let mut level = &mut stack[path[0]];
            for &i in &path[1..] {
                level = match &mut level.items[i] {
                    Item::Level(l) => l,
                    Item::Doc(_) => unreachable!(),
                };
            }
            level.items.push(Item::Doc(d));
        }
    }
}
