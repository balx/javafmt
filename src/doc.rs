// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.layout.Doc, LayoutSolver and com.google.googlejavaformat.Indent.

use crate::text::{self, jlen};
use std::rc::Rc;

/// Width used for documents that cannot be laid out on a single line.
pub const MAX_LINE_WIDTH: i32 = 1000;

/// Half-open range of input token indices; empty when `lo >= hi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub lo: i32,
    pub hi: i32,
}

impl Range {
    pub const EMPTY: Range = Range { lo: -1, hi: -1 };
    pub fn single(k: i32) -> Range {
        Range { lo: k, hi: k + 1 }
    }
    pub fn is_empty(self) -> bool {
        self.lo >= self.hi
    }
    pub fn span(self, o: Range) -> Range {
        if self.is_empty() {
            o
        } else if o.is_empty() {
            self
        } else {
            Range {
                lo: self.lo.min(o.lo),
                hi: self.hi.max(o.hi),
            }
        }
    }
}

pub type TagId = usize;

/// A break tag state store: whether each tag's break was taken.
#[derive(Default, Debug)]
pub struct Tags {
    pub taken: Vec<bool>,
}

impl Tags {
    pub fn new_tag(&mut self) -> TagId {
        self.taken.push(false);
        self.taken.len() - 1
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Indent {
    Const(i32),
    If(TagId, Box<Indent>, Box<Indent>),
}

impl Indent {
    pub const ZERO: Indent = Indent::Const(0);
    pub fn eval(&self, tags: &Tags) -> i32 {
        match self {
            Indent::Const(n) => *n,
            Indent::If(t, a, b) => {
                if tags.taken[*t] {
                    a.eval(tags)
                } else {
                    b.eval(tags)
                }
            }
        }
    }
    pub fn make_if(tag: TagId, then: &Indent, els: &Indent) -> Indent {
        Indent::If(tag, Box::new(then.clone()), Box::new(els.clone()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakMode {
    Unified,
    Fill,
    Forced,
}

#[derive(Debug)]
pub struct Break {
    pub mode: BreakMode,
    pub flat: Rc<str>,
    pub indent: Indent,
    pub tag: Option<TagId>,
}

impl Break {
    fn width(&self) -> i32 {
        if self.mode == BreakMode::Forced {
            MAX_LINE_WIDTH
        } else {
            jlen(&self.flat) as i32
        }
    }
}

/// A non-token input tok (comment, or whitespace around an imaginary token).
#[derive(Debug)]
pub struct TokDoc {
    /// Index into `Input::toks`.
    pub tok: usize,
    pub range: Range,
    /// The text laid out flat (Doc.Tok.flat).
    pub flat: String,
    pub width: i32,
}

#[derive(Debug)]
pub struct Group {
    pub indent: Indent,
    pub docs: Vec<Doc>,
    pub width: i32,
    pub range: Range,
}

impl Group {
    pub fn new(indent: Indent, docs: Vec<Doc>) -> Group {
        let width = total_width(&docs);
        let mut range = Range::EMPTY;
        for d in &docs {
            range = range.span(d.range());
        }
        Group {
            indent,
            docs,
            width,
            range,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Doc {
    Text(Rc<str>, Range),
    Lines(Rc<Vec<String>>, Range),
    Tok(Rc<TokDoc>),
    Space,
    Break(Rc<Break>),
    Group(Rc<Group>),
}

pub fn total_width(docs: &[Doc]) -> i32 {
    let mut w = 0;
    for d in docs {
        w += d.width();
        if w >= MAX_LINE_WIDTH {
            return MAX_LINE_WIDTH;
        }
    }
    w
}

impl Doc {
    pub fn width(&self) -> i32 {
        match self {
            Doc::Text(t, _) => {
                if text::contains_breaks(t) {
                    MAX_LINE_WIDTH
                } else {
                    jlen(t) as i32
                }
            }
            Doc::Lines(..) => MAX_LINE_WIDTH,
            Doc::Tok(t) => t.width,
            Doc::Space => 1,
            Doc::Break(b) => b.width(),
            Doc::Group(g) => g.width,
        }
    }

    pub fn range(&self) -> Range {
        match self {
            Doc::Text(_, r) | Doc::Lines(_, r) => *r,
            Doc::Tok(t) => t.range,
            Doc::Group(g) => g.range,
            _ => Range::EMPTY,
        }
    }

    pub fn append_flat(&self, sb: &mut String) {
        match self {
            Doc::Text(t, _) => sb.push_str(t),
            Doc::Lines(..) => panic!("Lines has no flat form"),
            Doc::Tok(t) => sb.push_str(&t.flat),
            Doc::Space => sb.push(' '),
            Doc::Break(b) => sb.push_str(&b.flat),
            Doc::Group(g) => {
                for d in &g.docs {
                    d.append_flat(sb);
                }
            }
        }
    }
}

fn group_flat(g: &Group) -> String {
    let mut s = String::new();
    for d in &g.docs {
        d.append_flat(&mut s);
    }
    s
}

/// An output operation produced by the solver.
#[derive(Debug)]
pub enum Action {
    Append(String, Range),
    /// Append a borrowed comment rewrite or text.
    Newline(usize),
    IndentTo(i32),
}

/// Rewrites comment toks for the column they start at (CommentsHelper).
pub trait CommentRewriter {
    fn rewrite(&self, tok: usize, max_width: i32, column0: i32) -> String;
}

#[derive(Clone, Copy)]
struct State {
    indent: i32,
    column: i32,
}

struct Solver<'a> {
    max_width: i32,
    comments: &'a dyn CommentRewriter,
    tags: &'a mut Tags,
    actions: Vec<Action>,
    line_indent: i32,
}

/// Lays out `doc`, returning the output actions (LayoutSolver.solve).
pub fn solve(
    doc: &Rc<Group>,
    max_width: i32,
    comments: &dyn CommentRewriter,
    tags: &mut Tags,
) -> Vec<Action> {
    let mut s = Solver {
        max_width,
        comments,
        tags,
        actions: Vec::new(),
        line_indent: 0,
    };
    s.group(
        doc,
        State {
            indent: 0,
            column: 0,
        },
    );
    s.actions
}

impl Solver<'_> {
    fn group(&mut self, group: &Group, state: State) -> State {
        let width = group.width;
        if state.column + width <= self.max_width {
            self.actions
                .push(Action::Append(group_flat(group), group.range));
            return State {
                column: state.column + width,
                ..state
            };
        }
        let broken = self.broken(
            group,
            State {
                indent: state.indent + group.indent.eval(self.tags),
                column: state.column,
            },
        );
        State {
            column: broken.column,
            ..state
        }
    }

    fn broken(&mut self, group: &Group, mut state: State) -> State {
        let mut seg_start = 0;
        let mut before: Option<&Break> = None;
        let mut previous_fits = true;
        for (i, doc) in group.docs.iter().enumerate() {
            if let Doc::Break(b) = doc {
                let (st, fits) =
                    self.segment(before, &group.docs[seg_start..i], previous_fits, state);
                state = st;
                previous_fits = fits;
                before = Some(b);
                seg_start = i + 1;
            }
        }
        self.segment(before, &group.docs[seg_start..], previous_fits, state)
            .0
    }

    fn segment(
        &mut self,
        before: Option<&Break>,
        segment: &[Doc],
        previous_fits: bool,
        mut state: State,
    ) -> (State, bool) {
        let segment_width = total_width(segment);
        if let Some(b) = before {
            let taken = match b.mode {
                BreakMode::Unified | BreakMode::Forced => true,
                BreakMode::Fill => {
                    !previous_fits || state.column + b.width() + segment_width > self.max_width
                }
            };
            state = self.break_op(b, taken, state);
        }
        let fits = state.column + segment_width <= self.max_width;
        for doc in segment {
            state = self.leaf(doc, state);
        }
        (state, fits)
    }

    fn break_op(&mut self, b: &Break, taken: bool, state: State) -> State {
        if let Some(t) = b.tag {
            self.tags.taken[t] = taken;
        }
        if taken {
            let indent = (state.indent + b.indent.eval(self.tags)).max(0);
            self.line_indent = indent;
            self.actions.push(Action::Newline(1));
            self.actions.push(Action::IndentTo(indent));
            return State {
                column: indent,
                ..state
            };
        }
        self.actions
            .push(Action::Append(b.flat.to_string(), Range::EMPTY));
        State {
            column: state.column + jlen(&b.flat) as i32,
            ..state
        }
    }

    fn leaf(&mut self, doc: &Doc, state: State) -> State {
        match doc {
            Doc::Group(g) => self.group(g, state),
            Doc::Text(t, r) => {
                self.actions.push(Action::Append(t.to_string(), *r));
                State {
                    column: state.column + doc.width(),
                    ..state
                }
            }
            Doc::Lines(lines, r) => {
                let indent = self.line_indent;
                self.actions.push(Action::Append(lines[0].clone(), *r));
                let mut newlines = 0;
                for line in &lines[1..] {
                    newlines += 1;
                    if line.is_empty() {
                        continue;
                    }
                    self.actions.push(Action::Newline(newlines));
                    newlines = 0;
                    if indent > 0 {
                        self.actions.push(Action::IndentTo(indent));
                    }
                    self.actions.push(Action::Append(line.clone(), *r));
                }
                if newlines > 0 {
                    self.actions.push(Action::Newline(newlines));
                }
                State {
                    column: state.column + MAX_LINE_WIDTH,
                    ..state
                }
            }
            Doc::Space => {
                self.actions.push(Action::Append(" ".into(), Range::EMPTY));
                State {
                    column: state.column + 1,
                    ..state
                }
            }
            Doc::Tok(t) => {
                let text = self.comments.rewrite(t.tok, self.max_width, state.column);
                let last_line_length = jlen(&text[text::last_line_start(&text)..]) as i32;
                self.actions.push(Action::Append(text, t.range));
                State {
                    column: state.column + last_line_length,
                    ..state
                }
            }
            Doc::Break(_) => unreachable!(),
        }
    }
}
