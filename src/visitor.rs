// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.JavaInputAstVisitor.

use crate::ast::*;
use crate::builder::{BlankLine, LayoutBuilder};
use crate::doc::{BreakMode, Indent, TagId};
use crate::input::Tok;
use crate::text::{self, jlen};
use std::collections::{HashMap, HashSet};

const MAX_ITEM_LENGTH_FOR_FILLING: i32 = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeclKind {
    None,
    Field,
    Parameter,
}

#[derive(Clone, Copy)]
enum AnnoOrMod<'a> {
    Mod(&'a Tok),
    Anno(Id),
}

pub struct Visitor<'a> {
    ast: &'a Ast,
    pub b: LayoutBuilder<'a>,
    src: &'a str,
    im: i32,
    minus_two: Indent,
    minus_four: Indent,
    plus_two: Indent,
    plus_four: Indent,
    in_expression: Vec<bool>,
    path: Vec<Id>,
    type_annotation_simple_names: HashSet<String>,
    hug_points: HashMap<Id, u32>,
    not_huggable: HashSet<Id>,
    pub markdown_javadoc_positions: HashSet<usize>,
}

const LOG_METHODS: &[&str] = &[
    "at",
    "atConfig",
    "atDebug",
    "atFine",
    "atFiner",
    "atFinest",
    "atInfo",
    "atMostEvery",
    "atSevere",
    "atWarning",
    "every",
    "log",
    "logVarargs",
    "perUnique",
    "withCause",
    "withStackTrace",
];

const TYPE_ANNOTATIONS: &[&str] = &[
    "org.jspecify.annotations.NonNull",
    "org.jspecify.annotations.Nullable",
    "org.checkerframework.checker.nullness.qual.NonNull",
    "org.checkerframework.checker.nullness.qual.Nullable",
];

impl<'a> Visitor<'a> {
    pub fn new(ast: &'a Ast, b: LayoutBuilder<'a>, src: &'a str, im: i32) -> Self {
        Visitor {
            ast,
            b,
            src,
            im,
            minus_two: Indent::Const(-2 * im),
            minus_four: Indent::Const(-4 * im),
            plus_two: Indent::Const(2 * im),
            plus_four: Indent::Const(4 * im),
            in_expression: vec![false],
            path: Vec::new(),
            type_annotation_simple_names: HashSet::new(),
            hug_points: HashMap::new(),
            not_huggable: HashSet::new(),
            markdown_javadoc_positions: HashSet::new(),
        }
    }

    // ---- small helpers ----

    fn k(&self, id: Id) -> &'a Kind {
        &self.ast.nodes[id].kind
    }
    fn start(&self, id: Id) -> usize {
        self.ast.start(id)
    }
    fn end(&self, id: Id) -> usize {
        self.ast.end(id)
    }
    fn zero() -> Indent {
        Indent::ZERO
    }
    fn token(&mut self, s: &str) {
        self.b.token(s);
    }
    fn token_i(&mut self, s: &str, plus_indent_comments_before: Indent) {
        self.b
            .token_full(s, true, plus_indent_comments_before, None, None);
    }
    fn token_break_trailing_comment(&mut self, s: &str, indent: Indent) {
        self.b.token_full(s, true, Indent::ZERO, Some(indent), None);
    }
    fn sync(&mut self, id: Id) {
        let s = self.start(id);
        if s != NOPOS {
            self.b.sync(s);
        }
    }
    fn mark_for_partial_format(&mut self) {
        if !*self.in_expression.last().unwrap() {
            self.b.mark_for_partial_format();
        }
    }
    fn gen_sym(&mut self) -> TagId {
        self.b.new_tag()
    }
    fn source(&self, id: Id) -> &'a str {
        let src: &'a str = self.src;
        &src[self.start(id)..self.end(id)]
    }
    fn length(&self, id: Id) -> i32 {
        jlen(self.source(id)) as i32
    }
    fn break_fill(&mut self, flat: &'static str) {
        self.b.break_to_fill(flat);
    }
    fn break_op(&mut self, flat: &'static str) {
        self.b.break_unified(flat);
    }

    fn scan_opt(&mut self, id: Option<Id>) {
        if let Some(id) = id {
            self.scan(id);
        }
    }

    pub fn scan(&mut self, id: Id) {
        if let Kind::AnyPattern = self.k(id) {
            self.token("_");
            return;
        }
        let in_expr = self.ast.is_expression(id) || *self.in_expression.last().unwrap();
        self.in_expression.push(in_expr);
        self.path.push(id);
        let previous = self.b.depth();
        self.visit(id);
        self.path.pop();
        self.in_expression.pop();
        self.b.check_closed(previous);
    }

    fn visit(&mut self, id: Id) {
        match self.k(id) {
            Kind::CompilationUnit { .. } => self.visit_compilation_unit(id),
            Kind::Class(_) => self.visit_class(id),
            Kind::Method(_) => self.visit_method(id),
            Kind::Variable(_) => {
                self.sync(id);
                let dir = self.field_annotation_direction(self.ast.var(id).mods);
                self.visit_variables(&[id], DeclKind::None, dir);
            }
            Kind::Block { .. } => self.visit_block(id, false, false, false),
            Kind::Empty => {
                self.sync(id);
                self.drop_empty_declarations();
            }
            Kind::Labeled { label, body } => {
                self.sync(id);
                self.b.open(Self::zero());
                self.token(label);
                self.token(":");
                self.b.forced_break();
                self.b.close();
                self.scan(*body);
            }
            Kind::ExprStmt { expr } => {
                self.sync(id);
                self.scan(*expr);
                self.token(";");
            }
            Kind::If { .. } => self.visit_if(id),
            Kind::Assert { cond, detail } => {
                self.sync(id);
                self.b.open(Self::zero());
                self.token("assert");
                self.b.space();
                self.b.open(if detail.is_none() {
                    Self::zero()
                } else {
                    self.plus_four.clone()
                });
                self.b.fence_comments();
                self.scan(*cond);
                if let Some(d) = detail {
                    self.break_op(" ");
                    self.token(":");
                    self.b.space();
                    self.scan(*d);
                }
                self.b.close();
                self.b.close();
                self.token(";");
            }
            Kind::Switch { selector, cases } | Kind::SwitchExpr { selector, cases } => {
                self.sync(id);
                self.visit_switch(*selector, cases);
            }
            Kind::Case { .. } => self.visit_case(id),
            Kind::While { cond, body } => {
                self.sync(id);
                self.token("while");
                self.b.space();
                self.token("(");
                self.b.header_start();
                self.scan(self.skip_paren(*cond));
                self.b.header_end();
                self.token(")");
                self.visit_statement(*body, true, true, false);
            }
            Kind::DoWhile { body, cond } => {
                self.sync(id);
                self.token("do");
                self.visit_statement(*body, true, true, true);
                if matches!(self.k(*body), Kind::Block { .. }) {
                    self.b.space();
                } else {
                    self.break_op(" ");
                }
                self.token("while");
                self.b.space();
                self.token("(");
                self.scan(self.skip_paren(*cond));
                self.token(")");
                self.token(";");
            }
            Kind::For { .. } => self.visit_for(id),
            Kind::ForEach { var, expr, body } => {
                self.sync(id);
                self.b.open(Self::zero());
                self.token("for");
                self.b.space();
                self.token("(");
                self.b.header_start();
                self.b.open(Self::zero());
                self.visit_to_declare(
                    DeclKind::None,
                    Dir::Horizontal,
                    *var,
                    Some(*expr),
                    ":",
                    None,
                );
                self.b.close();
                self.b.header_end();
                self.token(")");
                self.b.close();
                self.visit_statement(*body, true, true, false);
            }
            Kind::Break { label } | Kind::Continue { label } => {
                let is_break = matches!(self.k(id), Kind::Break { .. });
                self.sync(id);
                self.b.open(self.plus_four.clone());
                self.token(if is_break { "break" } else { "continue" });
                if let Some(l) = label {
                    self.break_op(" ");
                    self.token(l);
                }
                if is_break {
                    self.b.close();
                    self.token(";");
                } else {
                    self.token(";");
                    self.b.close();
                }
            }
            Kind::Return { expr } => {
                self.sync(id);
                self.token("return");
                if let Some(e) = expr {
                    self.b.space();
                    self.scan(*e);
                }
                self.token(";");
            }
            Kind::Throw { expr } => {
                self.sync(id);
                self.token("throw");
                self.b.space();
                self.scan(*expr);
                self.token(";");
            }
            Kind::Try { .. } => self.visit_try(id),
            Kind::Catch { .. } => panic!("expected manual descent into catch trees"),
            Kind::Synchronized { lock, block } => {
                self.sync(id);
                self.token("synchronized");
                self.b.space();
                self.token("(");
                self.b.header_start();
                self.b.open(self.plus_four.clone());
                self.b.break_unified("");
                self.scan(self.skip_paren(*lock));
                self.b.close();
                self.b.header_end();
                self.token(")");
                self.b.space();
                self.scan(*block);
            }
            Kind::Yield { value } => {
                self.sync(id);
                self.token("yield");
                self.b.space();
                self.scan(*value);
                self.token(";");
            }
            Kind::Ident { name } => {
                self.sync(id);
                self.token(name);
            }
            Kind::Select { .. } | Kind::ArrayAccess { .. } => {
                self.sync(id);
                self.visit_dot(id);
            }
            Kind::MethodCall { .. } => {
                self.sync(id);
                if self.handle_log_statement(id) {
                    return;
                }
                self.visit_dot(id);
            }
            Kind::Literal { .. } => self.visit_literal(id),
            Kind::Parens { expr } => {
                self.token("(");
                self.scan(*expr);
                self.token(")");
            }
            Kind::Assign { lhs, rhs } => {
                self.sync(id);
                self.b.open(self.plus_four.clone());
                self.scan(*lhs);
                self.b.space();
                self.split_token("=");
                self.break_op(" ");
                self.scan(*rhs);
                self.b.close();
            }
            Kind::CompoundAssign { op, lhs, rhs } => {
                self.sync(id);
                self.b.open(self.plus_four.clone());
                self.scan(*lhs);
                self.b.space();
                self.split_token(op);
                self.break_op(" ");
                self.scan(*rhs);
                self.b.close();
            }
            Kind::Unary { op, expr } => {
                self.sync(id);
                let name = op.name();
                if op.is_postfix() {
                    self.scan(*expr);
                    self.split_token(name);
                } else {
                    self.split_token(name);
                    if self.ambiguous_unary_operator(*op, *expr) {
                        self.b.space();
                    }
                    self.scan(*expr);
                }
            }
            Kind::Binary { .. } => self.visit_binary(id),
            Kind::Conditional { cond, t, f } => {
                self.sync(id);
                self.b.open(self.plus_four.clone());
                self.scan(*cond);
                self.break_op(" ");
                self.token("?");
                self.b.space();
                self.scan(*t);
                self.break_op(" ");
                self.token(":");
                self.b.space();
                self.scan(*f);
                self.b.close();
            }
            Kind::InstanceOf { expr, pattern } => {
                self.sync(id);
                self.b.open(self.plus_four.clone());
                self.scan(*expr);
                self.break_op(" ");
                self.b.open(Self::zero());
                self.token("instanceof");
                self.break_op(" ");
                self.scan(*pattern);
                self.b.close();
                self.b.close();
            }
            Kind::TypeCast { ty, expr } => {
                self.sync(id);
                self.b.open(self.plus_four.clone());
                self.token("(");
                self.scan(*ty);
                self.token(")");
                self.break_op(" ");
                self.scan(*expr);
                self.b.close();
            }
            Kind::Lambda { .. } => self.visit_lambda(id),
            Kind::MemberRef {
                expr,
                name,
                is_new,
                targs,
            } => {
                self.b.open(self.plus_four.clone());
                self.scan(*expr);
                self.b.break_unified("");
                self.b.op("::");
                self.add_type_arguments(targs, self.plus_four.clone());
                if *is_new {
                    self.token("new");
                } else {
                    self.token(name);
                }
                self.b.close();
            }
            Kind::NewClass { .. } => self.visit_new_class(id),
            Kind::NewArray { .. } => self.visit_new_array(id),
            Kind::PrimitiveType { name } => {
                self.sync(id);
                self.token(name);
            }
            Kind::ArrayType { .. } => {
                self.sync(id);
                self.visit_annotated_array_type(id);
            }
            Kind::ParameterizedType { base, args } => {
                self.sync(id);
                if args.is_empty() {
                    self.scan(*base);
                    self.token("<");
                    self.token(">");
                } else {
                    self.b.open(self.plus_four.clone());
                    self.scan(*base);
                    self.token("<");
                    self.b.break_unified("");
                    self.b.open(Self::zero());
                    let mut first = true;
                    for &a in args {
                        if !first {
                            self.token(",");
                            self.break_op(" ");
                        }
                        self.scan(a);
                        first = false;
                    }
                    self.b.close();
                    self.b.close();
                    self.token(">");
                }
            }
            Kind::Wildcard { kind, bound } => {
                self.sync(id);
                self.b.open(Self::zero());
                self.token("?");
                if let Some(bd) = bound {
                    self.b.open(self.plus_four.clone());
                    self.b.space();
                    self.token(if *kind == WildKind::Extends {
                        "extends"
                    } else {
                        "super"
                    });
                    self.break_op(" ");
                    self.scan(*bd);
                    self.b.close();
                }
                self.b.close();
            }
            Kind::UnionType { .. } => panic!("expected manual descent into union types"),
            Kind::IntersectionType { bounds } => {
                self.sync(id);
                self.b.open(self.plus_four.clone());
                let mut first = true;
                for &t in bounds {
                    if !first {
                        self.break_fill(" ");
                        self.token("&");
                        self.b.space();
                    }
                    self.scan(t);
                    first = false;
                }
                self.b.close();
            }
            Kind::AnnotatedType { annos, underlying } => {
                self.sync(id);
                match self.k(*underlying) {
                    Kind::Select { expr, name } => {
                        self.scan(*expr);
                        self.token(".");
                        self.visit_annotations(annos, false, false);
                        self.break_fill(" ");
                        self.token(name);
                    }
                    Kind::ArrayType { .. } => self.visit_annotated_array_type(id),
                    _ => {
                        self.visit_annotations(annos, false, false);
                        self.break_fill(" ");
                        self.scan(*underlying);
                    }
                }
            }
            Kind::Annotation { .. } => self.visit_annotation(id),
            Kind::TypeParameter {
                annotations,
                name,
                bounds,
            } => {
                self.sync(id);
                self.b.open(Self::zero());
                self.visit_annotations(annotations, false, true);
                self.token(name);
                if !bounds.is_empty() {
                    self.b.space();
                    self.token("extends");
                    self.b.open(self.plus_four.clone());
                    self.break_op(" ");
                    self.b.open(self.plus_four.clone());
                    let mut first = true;
                    for &t in bounds {
                        if !first {
                            self.break_fill(" ");
                            self.token("&");
                            self.b.space();
                        }
                        self.scan(t);
                        first = false;
                    }
                    self.b.close();
                    self.b.close();
                }
                self.b.close();
            }
            Kind::Modifiers { .. } => panic!("expected manual descent into modifiers"),
            Kind::BindingPattern { var } => {
                self.sync(id);
                let v = self.ast.var(*var);
                self.declare_one(
                    DeclKind::Parameter,
                    Dir::Horizontal,
                    Some(v.mods),
                    v.ty,
                    &v.name,
                    "",
                    "",
                    None,
                    None,
                    None,
                    None,
                );
            }
            Kind::RecordPattern {
                deconstructor,
                nested,
            } => {
                self.scan(*deconstructor);
                self.b.open(self.plus_four.clone());
                self.token("(");
                self.b.break_unified("");
                let mut first = true;
                for &p in nested {
                    if !first {
                        self.token(",");
                        self.break_op(" ");
                    }
                    first = false;
                    self.scan(p);
                }
                self.b.close();
                self.token(")");
            }
            Kind::AnyPattern => self.token("_"),
            Kind::ConstantLabel { expr } => self.scan(*expr),
            Kind::PatternLabel { pattern } => self.scan(*pattern),
            Kind::DefaultLabel => self.token("default"),
            Kind::Module { .. } => self.visit_module(id),
            Kind::Exports { pkg, modules } => {
                self.visit_directive("exports", "to", *pkg, modules.as_deref())
            }
            Kind::Opens { pkg, modules } => {
                self.visit_directive("opens", "to", *pkg, modules.as_deref())
            }
            Kind::Provides { service, impls } => {
                self.visit_directive("provides", "with", *service, Some(impls))
            }
            Kind::Requires { name } => {
                self.token("requires");
                self.b.space();
                loop {
                    if self.b.peek_is("static") {
                        self.token("static");
                        self.b.space();
                    } else if self.b.peek_is("transitive") {
                        self.token("transitive");
                        self.b.space();
                    } else {
                        break;
                    }
                }
                self.scan(*name);
                self.token(";");
            }
            Kind::Uses { name } => {
                self.token("uses");
                self.b.space();
                self.scan(*name);
                self.token(";");
            }
            Kind::Import { .. } => self.visit_import(id),
            Kind::Package { .. } => {}
        }
    }

    fn skip_paren(&self, id: Id) -> Id {
        match self.k(id) {
            Kind::Parens { expr } => *expr,
            _ => id,
        }
    }

    fn split_token(&mut self, op: &str) {
        for i in 0..op.len() {
            self.token(&op[i..i + 1]);
        }
    }

    // ---- compilation unit ----

    fn visit_compilation_unit(&mut self, id: Id) {
        let Kind::CompilationUnit {
            pkg,
            imports,
            decls,
            module,
        } = self.k(id)
        else {
            unreachable!()
        };
        self.record_markdown_javadoc_position(id);
        let mut after_first_token = false;
        if let Some(p) = pkg {
            self.mark_for_partial_format();
            let Kind::Package { annotations, name } = self.k(*p) else {
                unreachable!()
            };
            if !annotations.is_empty() {
                for &a in annotations {
                    self.b.forced_break();
                    self.scan(a);
                }
                self.b.forced_break();
            }
            self.b.open(self.plus_four.clone());
            self.token("package");
            self.b.space();
            self.visit_name(*name);
            self.b.close();
            self.token(";");
            self.b.forced_break();
            after_first_token = true;
        }
        self.drop_empty_declarations();
        if !imports.is_empty() {
            if after_first_token {
                self.b.blank_line_wanted(BlankLine::Yes);
            }
            for &i in imports {
                self.mark_for_partial_format();
                self.b.blank_line_wanted(BlankLine::Preserve);
                self.scan(i);
                self.b.forced_break();
            }
            after_first_token = true;
        }
        self.drop_empty_declarations();
        for &t in decls {
            if after_first_token {
                self.b.blank_line_wanted(BlankLine::Yes);
            }
            self.mark_for_partial_format();
            self.scan(t);
            self.b.forced_break();
            after_first_token = true;
            self.drop_empty_declarations();
        }
        if let Some(m) = module {
            if after_first_token {
                self.b.blank_line_wanted(BlankLine::Yes);
            }
            self.mark_for_partial_format();
            self.visit_module(*m);
            self.b.forced_break();
        }
        self.mark_for_partial_format();
    }

    fn drop_empty_declarations(&mut self) {
        while self.b.peek_is(";") {
            self.b.forced_break();
            self.mark_for_partial_format();
            self.token(";");
        }
    }

    fn javadoc_position(&self, id: Id) -> Option<usize> {
        let pos = self.start(id);
        if pos == NOPOS {
            return None;
        }
        let input = self.b.input;
        let token = input.token_at(pos)?;
        for &t in input.tokens[token].before.iter().rev() {
            let tok = &input.toks[t];
            if tok.text.starts_with("/**") || tok.text.starts_with("///") {
                return Some(tok.position);
            }
        }
        None
    }

    fn record_markdown_javadoc_position(&mut self, id: Id) {
        if let Some(pos) = self.javadoc_position(id) {
            if self.src[pos..].starts_with("///") {
                self.markdown_javadoc_positions.insert(pos);
            }
        }
    }

    fn has_javadoc(&self, id: Id) -> bool {
        self.javadoc_position(id).is_some()
    }

    // ---- classes ----

    fn visit_class(&mut self, id: Id) {
        let c = self.ast.class(id);
        if c.implicit {
            self.b.open(self.minus_two.clone());
            self.add_body_declarations(&c.members, false, true);
            self.b.close();
            return;
        }
        self.record_markdown_javadoc_position(id);
        match c.kind {
            ClassKind::Annotation => self.visit_annotation_type(id),
            ClassKind::Class | ClassKind::Interface => self.visit_class_declaration(id),
            ClassKind::Enum => self.visit_enum_declaration(id),
            ClassKind::Record => self.visit_record_declaration(id),
        }
    }

    fn visit_annotation_type(&mut self, id: Id) {
        let c = self.ast.class(id);
        self.sync(id);
        self.b.open(Self::zero());
        self.type_declaration_modifiers(c.mods);
        self.b.open(Self::zero());
        self.token("@");
        self.token("interface");
        self.break_op(" ");
        self.token(&c.name);
        self.b.close();
        self.b.close();
        self.add_body_declarations(&c.members, true, true);
        self.b.guess_token(";");
    }

    fn visit_class_declaration(&mut self, id: Id) {
        let c = self.ast.class(id);
        self.sync(id);
        self.type_declaration_modifiers(c.mods);
        let has_super = c.extends.is_some();
        let has_ifaces = !c.implements.is_empty();
        let has_permits = !c.permits.is_empty();
        self.token(if c.kind == ClassKind::Interface {
            "interface"
        } else {
            "class"
        });
        self.b.space();
        self.token(&c.name);
        if !c.tparams.is_empty() {
            self.token("<");
        }
        self.b.open(self.plus_four.clone());
        if !c.tparams.is_empty() {
            let ind = if has_super || has_ifaces || has_permits {
                self.plus_four.clone()
            } else {
                Self::zero()
            };
            self.type_parameters_rest(&c.tparams, ind);
        }
        if let Some(e) = c.extends {
            self.break_fill(" ");
            self.token("extends");
            self.b.space();
            self.scan(e);
        }
        self.class_declaration_type_list(
            if c.kind == ClassKind::Interface {
                "extends"
            } else {
                "implements"
            },
            &c.implements,
        );
        self.class_declaration_type_list("permits", &c.permits);
        self.b.close();
        self.add_body_declarations(&c.members, true, true);
        self.drop_empty_declarations();
    }

    fn class_declaration_type_list(&mut self, token: &str, types: &[Id]) {
        if types.is_empty() {
            return;
        }
        self.break_fill(" ");
        self.b.open(if types.len() > 1 {
            self.plus_four.clone()
        } else {
            Self::zero()
        });
        self.token(token);
        self.b.space();
        let mut first = true;
        for &t in types {
            if !first {
                self.token(",");
                self.break_op(" ");
            }
            self.scan(t);
            first = false;
        }
        self.b.close();
    }

    fn visit_enum_declaration(&mut self, id: Id) {
        let c = self.ast.class(id);
        self.sync(id);
        self.b.open(Self::zero());
        self.type_declaration_modifiers(c.mods);
        self.b.open(self.plus_four.clone());
        self.token("enum");
        self.break_op(" ");
        self.token(&c.name);
        self.b.close();
        self.b.close();
        if !c.implements.is_empty() {
            self.b.open(self.plus_four.clone());
            self.break_op(" ");
            self.b.open(self.plus_four.clone());
            self.token("implements");
            self.break_op(" ");
            self.b.open(Self::zero());
            let mut first = true;
            for &t in &c.implements {
                if !first {
                    self.token(",");
                    self.break_fill(" ");
                }
                self.scan(t);
                first = false;
            }
            self.b.close();
            self.b.close();
            self.b.close();
        }
        self.b.space();
        self.token_break_trailing_comment("{", self.plus_two.clone());
        let mut constants = Vec::new();
        let mut members = Vec::new();
        for &m in &c.members {
            if matches!(self.k(m), Kind::Variable(v) if v.is_enum_constant) {
                constants.push(m);
            } else {
                members.push(m);
            }
        }
        if constants.is_empty() && members.is_empty() {
            if self.b.peek_is(";") {
                self.b.open(self.plus_two.clone());
                self.b.forced_break();
                self.token(";");
                self.b.forced_break();
                self.drop_empty_declarations();
                self.b.close();
                self.b.open(Self::zero());
                self.b.forced_break();
                self.b.blank_line_wanted(BlankLine::No);
                self.token_i("}", self.plus_two.clone());
                self.b.close();
            } else {
                self.b.open(Self::zero());
                self.b.blank_line_wanted(BlankLine::No);
                self.token("}");
                self.b.close();
            }
        } else {
            self.b.open(self.plus_two.clone());
            self.b.blank_line_wanted(BlankLine::No);
            self.b.forced_break();
            self.b.open(Self::zero());
            let mut first = true;
            for &ec in &constants {
                if !first {
                    self.token(",");
                    self.b.forced_break();
                    self.b.blank_line_wanted(BlankLine::Preserve);
                }
                self.mark_for_partial_format();
                self.visit_enum_constant_declaration(ec);
                first = false;
            }
            if self.b.peek_is(",") {
                self.token(",");
                self.b.forced_break();
            }
            self.b.close();
            self.b.close();
            if self.b.peek_is(";") {
                self.b.open(self.plus_two.clone());
                self.b.fence_comments();
                self.token(";");
                self.b.forced_break();
                self.drop_empty_declarations();
                self.b.close();
            }
            self.b.open(Self::zero());
            self.add_body_declarations(&members, false, false);
            self.b.forced_break();
            self.b.blank_line_wanted(BlankLine::No);
            self.mark_for_partial_format();
            self.token_i("}", self.plus_two.clone());
            self.b.close();
        }
        self.b.guess_token(";");
    }

    fn visit_enum_constant_declaration(&mut self, id: Id) {
        self.record_markdown_javadoc_position(id);
        let v = self.ast.var(id);
        let (_, annos) = self.ast.mods(v.mods);
        for &a in annos {
            self.scan(a);
            self.b.forced_break();
        }
        self.token(&v.name);
        let init = v.init.unwrap();
        let Kind::NewClass { args, body, .. } = self.k(init) else {
            unreachable!()
        };
        if args.is_empty() {
            self.b.guess_token("(");
            self.b.guess_token(")");
        } else {
            if body.is_some() {
                self.do_not_hug(init);
            }
            self.add_arguments(args, self.plus_four.clone(), Self::zero());
        }
        if let Some(body) = body {
            let members = &self.ast.class(*body).members;
            self.add_body_declarations(members, true, true);
        }
    }

    fn visit_record_declaration(&mut self, id: Id) {
        let c = self.ast.class(id);
        self.sync(id);
        self.type_declaration_modifiers(c.mods);
        let has_ifaces = !c.implements.is_empty();
        self.token("record");
        self.b.space();
        self.token(&c.name);
        if !c.tparams.is_empty() {
            self.token("<");
        }
        self.b.open(self.plus_four.clone());
        if !c.tparams.is_empty() {
            let ind = if has_ifaces {
                self.plus_four.clone()
            } else {
                Self::zero()
            };
            self.type_parameters_rest(&c.tparams, ind);
        }
        self.token("(");
        if !c.components.is_empty() {
            self.break_fill("");
        }
        self.visit_formals(None, &c.components);
        self.token(")");
        if has_ifaces {
            self.break_fill(" ");
            self.b.open(if c.implements.len() > 1 {
                self.plus_four.clone()
            } else {
                Self::zero()
            });
            self.token("implements");
            self.b.space();
            let mut first = true;
            for &t in &c.implements {
                if !first {
                    self.token(",");
                    self.break_op(" ");
                }
                self.scan(t);
                first = false;
            }
            self.b.close();
        }
        self.b.close();
        self.add_body_declarations(&c.members, true, true);
        self.drop_empty_declarations();
    }

    fn type_parameters_rest(&mut self, tparams: &[Id], indent: Indent) {
        self.b.open(indent);
        self.b.break_unified("");
        self.b.open(Self::zero());
        let mut first = true;
        for &t in tparams {
            if !first {
                self.token(",");
                self.break_op(" ");
            }
            self.scan(t);
            first = false;
        }
        self.token(">");
        self.b.close();
        self.b.close();
    }

    fn add_body_declarations(&mut self, decls: &[Id], braces: bool, first0: bool) {
        if decls.is_empty() {
            if braces {
                self.b.space();
                self.token_break_trailing_comment("{", self.plus_two.clone());
                self.b.blank_line_wanted(BlankLine::No);
                self.b.open(Self::zero());
                if self.b.peek_is(";") {
                    self.b.open(self.plus_two.clone());
                    self.drop_empty_declarations();
                    self.b.close();
                    self.b.forced_break();
                }
                self.token_i("}", self.plus_two.clone());
                self.b.close();
            }
            return;
        }
        if braces {
            self.b.space();
            self.token_break_trailing_comment("{", self.plus_two.clone());
            self.b.open(Self::zero());
        }
        self.b.open(self.plus_two.clone());
        let mut first = first0;
        let mut last_one_got_blank_line_before = false;
        let mut i = 0;
        while i < decls.len() {
            let decl = decls[i];
            i += 1;
            self.drop_empty_declarations();
            self.b.forced_break();
            let is_var = self.ast.is_variable(decl);
            let this_one_gets_blank_line_before = !is_var || self.has_javadoc(decl);
            if first {
                self.b.blank_line_wanted(BlankLine::Preserve);
            } else if this_one_gets_blank_line_before || last_one_got_blank_line_before {
                self.b.blank_line_wanted(BlankLine::Yes);
            }
            self.mark_for_partial_format();
            if is_var {
                let fragments = self.variable_fragments(decls, &mut i, decl);
                let dir = self.field_annotation_direction(self.ast.var(decl).mods);
                self.visit_variables(&fragments, DeclKind::Field, dir);
            } else {
                self.scan(decl);
            }
            first = false;
            last_one_got_blank_line_before = this_one_gets_blank_line_before;
        }
        self.drop_empty_declarations();
        self.b.forced_break();
        self.b.close();
        self.b.forced_break();
        self.mark_for_partial_format();
        if braces {
            self.b.blank_line_wanted(BlankLine::No);
            self.token_i("}", self.plus_two.clone());
            self.b.close();
        }
    }

    /// Collects the fragments of a multi-variable declaration (same start position).
    fn variable_fragments(&self, list: &[Id], i: &mut usize, first: Id) -> Vec<Id> {
        let mut v = Vec::new();
        if self.ast.is_variable(first) {
            let start = self.start(first);
            v.push(first);
            while *i < list.len() && self.ast.is_variable(list[*i]) && self.start(list[*i]) == start
            {
                v.push(list[*i]);
                *i += 1;
            }
        }
        v
    }

    // ---- modifiers ----

    fn type_declaration_modifiers(&mut self, mods: Id) {
        let annos = self.ast.mods(mods).1.to_vec();
        let type_annotations = self.visit_modifiers(mods, &annos, Dir::Vertical, None);
        self.vertical_annotations(&type_annotations);
    }

    fn vertical_annotations(&mut self, annos: &[Id]) {
        for &a in annos {
            self.b.forced_break();
            self.scan(a);
            self.b.forced_break();
        }
    }

    fn visit_and_break_modifiers(&mut self, mods: Id, dir: Dir, decl_anno_break: Option<TagId>) {
        let annos = self.ast.mods(mods).1.to_vec();
        let type_annotations = self.visit_modifiers(mods, &annos, dir, decl_anno_break);
        self.visit_annotations(&type_annotations, false, true);
    }

    fn visit_modifiers(
        &mut self,
        mods: Id,
        annos: &[Id],
        dir: Dir,
        decl_anno_break: Option<TagId>,
    ) -> Vec<Id> {
        let (decl_mods, type_annos) = self.split_modifiers(mods, annos);
        self.visit_split_modifiers(decl_mods, type_annos, dir, decl_anno_break)
    }

    fn add_break_list(&mut self, dir: Dir, tag: Option<TagId>) {
        if dir == Dir::Vertical {
            self.b.break_op(BreakMode::Forced, "", Indent::ZERO, tag);
        } else {
            self.b.break_op(BreakMode::Unified, " ", Indent::ZERO, tag);
        }
    }

    fn add_break_fill_list(&mut self) {
        self.b.open(Self::zero());
        self.b.break_op(BreakMode::Fill, " ", Indent::ZERO, None);
        self.b.close();
    }

    fn visit_split_modifiers(
        &mut self,
        decl_mods: Vec<AnnoOrMod<'a>>,
        type_annos: Vec<Id>,
        dir: Dir,
        decl_anno_break: Option<TagId>,
    ) -> Vec<Id> {
        if decl_mods.is_empty() {
            return type_annos;
        }
        let mut q: std::collections::VecDeque<AnnoOrMod<'a>> = decl_mods.into();
        self.b.open(Self::zero());
        let mut first = true;
        let mut last_was_annotation = false;
        while matches!(q.front(), Some(AnnoOrMod::Anno(_))) {
            if !first {
                self.add_break_list(dir, decl_anno_break);
            }
            self.format_annotation_or_modifier(&mut q);
            first = false;
            last_was_annotation = true;
        }
        self.b.close();
        if q.is_empty() {
            self.add_break_list(dir, decl_anno_break);
            return type_annos;
        }
        if last_was_annotation {
            self.add_break_list(dir, decl_anno_break);
        }
        self.b.open(Self::zero());
        let mut first = true;
        while !q.is_empty() {
            if !first {
                self.add_break_fill_list();
            }
            self.format_annotation_or_modifier(&mut q);
            first = false;
        }
        self.b.close();
        self.add_break_fill_list();
        type_annos
    }

    fn format_annotation_or_modifier(&mut self, q: &mut std::collections::VecDeque<AnnoOrMod<'a>>) {
        match q.pop_front().unwrap() {
            AnnoOrMod::Mod(t) => {
                self.token(&t.text);
                if t.text == "non" {
                    for _ in 0..2 {
                        if let Some(AnnoOrMod::Mod(t2)) = q.pop_front() {
                            self.token(&t2.text);
                        }
                    }
                }
            }
            AnnoOrMod::Anno(a) => self.scan(a),
        }
    }

    fn split_modifiers(&mut self, mods: Id, annos: &[Id]) -> (Vec<AnnoOrMod<'a>>, Vec<Id>) {
        let (flags, _) = self.ast.mods(mods);
        if annos.is_empty() && !is_modifier(self.b.peek_token().unwrap_or(""), flags) {
            return (Vec::new(), Vec::new());
        }
        let ranges: Vec<(usize, usize)> = annos
            .iter()
            .map(|&a| (self.start(a), self.end(a)))
            .collect();
        let in_anno = |p: usize| ranges.iter().any(|&(s, e)| s <= p && p < e);
        let toks = self.b.peek_tokens(self.start(mods), |t| {
            in_anno(t.position) || is_modifier(&t.text, flags)
        });
        let mut all: Vec<(usize, AnnoOrMod<'a>)> = Vec::new();
        for t in toks {
            if !in_anno(t.position) {
                all.push((t.position, AnnoOrMod::Mod(t)));
            }
        }
        for &a in annos {
            all.push((self.start(a), AnnoOrMod::Anno(a)));
        }
        all.sort_by_key(|(p, _)| *p);
        let modifiers: Vec<AnnoOrMod<'a>> = all.into_iter().map(|(_, m)| m).collect();
        let mut idx = modifiers.len() as i64 - 1;
        let mut type_annos = Vec::new();
        while idx >= 0 {
            match modifiers[idx as usize] {
                AnnoOrMod::Anno(a) if self.is_type_annotation(a) => type_annos.push(a),
                _ => break,
            }
            idx -= 1;
        }
        type_annos.reverse();
        (modifiers[..(idx + 1) as usize].to_vec(), type_annos)
    }

    fn is_type_annotation(&self, a: Id) -> bool {
        let Kind::Annotation { ty, .. } = self.k(a) else {
            return false;
        };
        match self.k(*ty) {
            Kind::Ident { name } => self.type_annotation_simple_names.contains(name),
            _ => false,
        }
    }

    // ---- imports ----

    fn visit_import(&mut self, id: Id) {
        let Kind::Import {
            is_static,
            is_module,
            name,
        } = self.k(id)
        else {
            unreachable!()
        };
        // checkForTypeAnnotation
        let simple = match self.k(*name) {
            Kind::Ident { name } => name.as_str(),
            Kind::Select { name, .. } => name.as_str(),
            _ => "",
        };
        let qualified = self.qualified_name(*name);
        if TYPE_ANNOTATIONS.contains(&qualified.as_str())
            && qualified.ends_with(&format!(".{simple}"))
        {
            self.type_annotation_simple_names.insert(simple.to_string());
        }
        self.sync(id);
        self.token("import");
        self.b.space();
        if *is_module {
            self.token("module");
            self.b.space();
        }
        if *is_static {
            self.token("static");
            self.b.space();
        }
        self.visit_name(*name);
        self.token(";");
    }

    fn qualified_name(&self, id: Id) -> String {
        match self.k(id) {
            Kind::Ident { name } => name.clone(),
            Kind::Select { expr, name } => format!("{}.{}", self.qualified_name(*expr), name),
            _ => String::new(),
        }
    }

    fn visit_name(&mut self, id: Id) {
        let mut stack = Vec::new();
        let mut node = id;
        while let Kind::Select { expr, name } = self.k(node) {
            stack.push(name.as_str());
            node = *expr;
        }
        if let Kind::Ident { name } = self.k(node) {
            stack.push(name.as_str());
        }
        stack.reverse();
        let mut first = true;
        for n in stack {
            if !first {
                self.token(".");
            }
            self.token(n);
            first = false;
        }
    }

    // ---- modules ----

    fn visit_module(&mut self, id: Id) {
        let Kind::Module {
            annos,
            open,
            name,
            directives,
        } = self.k(id)
        else {
            unreachable!()
        };
        self.record_markdown_javadoc_position(id);
        for &a in annos {
            self.scan(a);
            self.b.forced_break();
        }
        if *open {
            self.token("open");
            self.b.space();
        }
        self.token("module");
        self.b.space();
        self.scan(*name);
        self.b.space();
        if directives.is_empty() {
            self.token_break_trailing_comment("{", self.plus_two.clone());
            self.b.blank_line_wanted(BlankLine::No);
            self.token_i("}", self.plus_two.clone());
        } else {
            self.b.open(self.plus_two.clone());
            self.token("{");
            self.b.forced_break();
            let mut previous: Option<std::mem::Discriminant<Kind>> = None;
            for &d in directives {
                self.mark_for_partial_format();
                let disc = std::mem::discriminant(self.k(d));
                let yes = previous.map(|p| p != disc).unwrap_or(false);
                self.b
                    .blank_line_wanted(if yes { BlankLine::Yes } else { BlankLine::No });
                self.b.forced_break();
                self.scan(d);
                previous = Some(disc);
            }
            self.b.close();
            self.b.forced_break();
            self.mark_for_partial_format();
            self.token("}");
        }
    }

    fn visit_directive(&mut self, name: &str, sep: &str, expr: Id, items: Option<&[Id]>) {
        self.token(name);
        self.b.space();
        self.scan(expr);
        if let Some(items) = items {
            self.b.open(self.plus_four.clone());
            self.b.space();
            self.token(sep);
            self.b.forced_break();
            let mut first = true;
            for &i in items {
                if !first {
                    self.token(",");
                    self.b.forced_break();
                }
                self.scan(i);
                first = false;
            }
            self.token(";");
            self.b.close();
        } else {
            self.token(";");
        }
    }

    // ---- annotations ----

    fn visit_annotations(&mut self, annos: &[Id], break_before: bool, break_after: bool) {
        if annos.is_empty() {
            return;
        }
        if break_before {
            self.break_fill(" ");
        }
        let mut first = true;
        for &a in annos {
            if !first {
                self.break_fill(" ");
            }
            self.scan(a);
            first = false;
        }
        if break_after {
            self.break_fill(" ");
        }
    }

    fn visit_annotation(&mut self, id: Id) {
        self.sync(id);
        let Kind::Annotation { ty, args } = self.k(id) else {
            unreachable!()
        };
        // visitSingleMemberAnnotation
        if args.len() == 1 && !matches!(self.k(args[0]), Kind::Assign { .. }) {
            let value = args[0];
            let is_array = matches!(self.k(value), Kind::NewArray { .. });
            self.b.open(if is_array {
                Self::zero()
            } else {
                self.plus_four.clone()
            });
            self.token("@");
            self.scan(*ty);
            self.token("(");
            if !is_array {
                self.b.break_unified("");
            }
            self.scan(value);
            self.b.close();
            self.token(")");
            return;
        }
        self.b.open(Self::zero());
        self.token("@");
        self.scan(*ty);
        if !args.is_empty() {
            self.b.open(self.plus_four.clone());
            self.token("(");
            self.b.break_unified("");
            let has_array_initializer = args.iter().any(|&a| self.is_array_value(a));
            let mut first = true;
            for &a in args {
                if !first {
                    self.token(",");
                    if has_array_initializer {
                        self.b.forced_break();
                    } else {
                        self.break_op(" ");
                    }
                }
                if let Kind::Assign { lhs, rhs } = self.k(a) {
                    let is_array = matches!(self.k(*rhs), Kind::NewArray { .. });
                    self.sync(a);
                    self.b.open(if is_array {
                        Self::zero()
                    } else {
                        self.plus_four.clone()
                    });
                    self.scan(*lhs);
                    self.b.space();
                    self.token("=");
                    if is_array {
                        self.b.space();
                    } else {
                        self.break_op(" ");
                    }
                    self.scan(*rhs);
                    self.b.close();
                } else {
                    self.scan(a);
                }
                first = false;
            }
            self.token(")");
            self.b.close();
            self.b.close();
            return;
        } else if self.b.peek_is("(") {
            self.token("(");
            self.token(")");
        }
        self.b.close();
    }

    fn is_array_value(&self, a: Id) -> bool {
        match self.k(a) {
            Kind::Assign { rhs, .. } => matches!(self.k(*rhs), Kind::NewArray { elem: None, .. }),
            _ => false,
        }
    }

    // ---- arrays ----

    fn visit_new_array(&mut self, id: Id) {
        let Kind::NewArray {
            elem,
            dims,
            inits,
            dim_annos,
        } = self.k(id)
        else {
            unreachable!()
        };
        if let Some(elem) = elem {
            self.b.open(self.plus_four.clone());
            self.token("new");
            self.b.space();
            let (base, extracted) = self.extract_dims(*elem, true);
            let mut dim_exprs: std::collections::VecDeque<Id> = dims.iter().copied().collect();
            let mut annotations: std::collections::VecDeque<Vec<Id>> =
                std::collections::VecDeque::new();
            annotations.push_back(Vec::new());
            annotations.extend(dim_annos.iter().cloned());
            annotations.extend(extracted);
            self.scan_opt(base);
            self.b.open(Self::zero());
            self.maybe_add_dims(&mut dim_exprs, &mut annotations);
            self.b.close();
            self.b.close();
        }
        if let Some(inits) = inits {
            if elem.is_some() {
                self.b.space();
            }
            self.visit_array_initializer(inits);
        }
    }

    fn visit_array_initializer(&mut self, exprs: &[Id]) {
        if exprs.is_empty() {
            self.token_break_trailing_comment("{", self.plus_two.clone());
            if self.b.peek_is(",") {
                self.token(",");
            }
            self.token_i("}", self.plus_two.clone());
            return;
        }
        let cols = self.arguments_are_tabular(exprs);
        if cols != -1 {
            let cols = cols as usize;
            self.b.open(self.plus_two.clone());
            self.token("{");
            self.b.forced_break();
            let mut first_row = true;
            for row in exprs.chunks(cols) {
                if !first_row {
                    self.b.forced_break();
                }
                self.b.open(
                    if matches!(self.k(row[0]), Kind::NewArray { .. }) || cols == 1 {
                        Self::zero()
                    } else {
                        self.plus_four.clone()
                    },
                );
                let mut first = true;
                for &item in row {
                    if !first {
                        self.token(",");
                        self.break_fill(" ");
                    }
                    self.scan(item);
                    first = false;
                }
                self.b.guess_token(",");
                self.b.close();
                first_row = false;
            }
            self.b.break_indent(self.minus_two.clone());
            self.b.close();
            self.token_i("}", self.plus_two.clone());
            return;
        }
        let mut in_member_value_pair = false;
        let n = self.path.len();
        for i in 0..2 {
            if n < i + 1 {
                break;
            }
            if matches!(self.k(self.path[n - 1 - i]), Kind::Annotation { .. }) {
                in_member_value_pair = true;
                break;
            }
        }
        let short_items = self.has_only_short_items(exprs);
        let allow_filled = short_items || !in_member_value_pair;
        self.b.open(self.plus_two.clone());
        self.token_break_trailing_comment("{", self.plus_two.clone());
        let has_trailing_comma = self.has_trailing_token(exprs, ",");
        self.b.break_op(
            if has_trailing_comma {
                BreakMode::Forced
            } else {
                BreakMode::Unified
            },
            "",
            Indent::ZERO,
            None,
        );
        if allow_filled {
            self.b.open(Self::zero());
        }
        let mode = if short_items {
            BreakMode::Fill
        } else {
            BreakMode::Unified
        };
        let mut first = true;
        for &e in exprs {
            if !first {
                self.token(",");
                self.b.break_op(mode, " ", Indent::ZERO, None);
            }
            self.scan(e);
            first = false;
        }
        self.b.guess_token(",");
        if allow_filled {
            self.b.close();
        }
        self.b.break_indent(self.minus_two.clone());
        self.b.close();
        self.token_i("}", self.plus_two.clone());
    }

    fn has_only_short_items(&self, exprs: &[Id]) -> bool {
        for &e in exprs {
            let s = self.start(e);
            let len = self.end(e) - s;
            if self.b.actual_size(s, len) >= MAX_ITEM_LENGTH_FOR_FILLING {
                return false;
            }
        }
        true
    }

    fn has_trailing_token(&self, nodes: &[Id], token: &str) -> bool {
        let Some(&last) = nodes.last() else {
            return false;
        };
        let input = self.b.input;
        match input.token_at(self.end(last)) {
            Some(t) => input.tok(t).text == token,
            None => false,
        }
    }

    /// DimensionHelpers.extractDims: the base type and the annotations of each dimension.
    fn extract_dims(&self, node: Id, sorted: bool) -> (Option<Id>, Vec<Vec<Id>>) {
        let mut dims: std::collections::VecDeque<Vec<Id>> = std::collections::VecDeque::new();
        let base = self.extract_dims_rec(&mut dims, node);
        let mut dims: Vec<Vec<Id>> = dims.into();
        if sorted {
            // reorderBySourcePosition
            let mut last_annotation: i64 = -1;
            let mut last_pos: i64 = -1;
            for (idx, dim) in dims.iter().enumerate() {
                if let Some(&first) = dim.first() {
                    let pos = self.start(first) as i64;
                    if pos < last_pos {
                        let k = (last_annotation + 1) as usize;
                        let n = dims.len().max(1);
                        dims.rotate_left(k % n);
                        return (Some(base), dims);
                    }
                    last_pos = pos;
                    last_annotation = idx as i64;
                }
            }
        }
        (Some(base), dims)
    }

    fn extract_dims_rec(&self, dims: &mut std::collections::VecDeque<Vec<Id>>, node: Id) -> Id {
        match self.k(node) {
            Kind::ArrayType { elem } => self.extract_dims_rec(dims, *elem),
            Kind::AnnotatedType { annos, underlying } => {
                if !matches!(self.k(*underlying), Kind::ArrayType { .. }) {
                    return node;
                }
                let n = self.extract_dims_rec(dims, *underlying);
                dims.push_front(annos.clone());
                n
            }
            _ => node,
        }
    }

    fn visit_annotated_array_type(&mut self, id: Id) {
        let (base, dims) = self.extract_dims(id, true);
        self.b.open(self.plus_four.clone());
        self.scan_opt(base);
        let mut dims: std::collections::VecDeque<Vec<Id>> = dims.into();
        self.maybe_add_dims(&mut std::collections::VecDeque::new(), &mut dims);
        self.b.close();
    }

    fn maybe_add_dims(
        &mut self,
        dim_exprs: &mut std::collections::VecDeque<Id>,
        annotations: &mut std::collections::VecDeque<Vec<Id>>,
    ) {
        let mut last_was_annotation = false;
        while let Some(t) = self.b.peek_token() {
            match t {
                "@" => {
                    let Some(dim_annos) = annotations.pop_front() else {
                        return;
                    };
                    if dim_annos.is_empty() {
                        continue;
                    }
                    self.break_fill(" ");
                    self.visit_annotations(&dim_annos, false, false);
                    last_was_annotation = true;
                }
                "[" => {
                    if last_was_annotation {
                        self.break_fill(" ");
                    } else {
                        self.break_fill("");
                    }
                    self.token("[");
                    if self.b.peek_token() != Some("]") {
                        if let Some(e) = dim_exprs.pop_front() {
                            self.scan(e);
                        }
                    }
                    self.token("]");
                    last_was_annotation = false;
                }
                "." => {
                    if self.b.peek_token_at(1) != Some(".") || self.b.peek_token_at(2) != Some(".")
                    {
                        return;
                    }
                    if last_was_annotation {
                        self.break_fill(" ");
                    } else {
                        self.break_fill("");
                    }
                    self.b.op("...");
                    last_was_annotation = false;
                }
                _ => return,
            }
        }
    }

    // ---- statements ----

    fn visit_block(
        &mut self,
        id: Id,
        collapse_empty: bool,
        allow_leading_blank: bool,
        allow_trailing_blank: bool,
    ) {
        self.sync(id);
        let Kind::Block { is_static, stmts } = self.k(id) else {
            unreachable!()
        };
        if *is_static {
            self.token("static");
            self.b.space();
        }
        if collapse_empty && stmts.is_empty() {
            if self.b.peek_is(";") {
                self.token(";");
            } else {
                self.token_break_trailing_comment("{", self.plus_two.clone());
                self.b.blank_line_wanted(BlankLine::No);
                self.token_i("}", self.plus_two.clone());
            }
        } else {
            self.b.open(Self::zero());
            self.b.open(self.plus_two.clone());
            self.token_break_trailing_comment("{", self.plus_two.clone());
            self.b.blank_line_wanted(if allow_leading_blank {
                BlankLine::Preserve
            } else {
                BlankLine::No
            });
            self.visit_statements(stmts);
            self.b.close();
            self.b.forced_break();
            self.b.close();
            self.b.blank_line_wanted(if allow_trailing_blank {
                BlankLine::Preserve
            } else {
                BlankLine::No
            });
            self.mark_for_partial_format();
            self.token_i("}", self.plus_two.clone());
        }
    }

    fn visit_statement(
        &mut self,
        id: Id,
        collapse_empty: bool,
        allow_leading: bool,
        allow_trailing: bool,
    ) {
        self.sync(id);
        if matches!(self.k(id), Kind::Block { .. }) {
            self.b.space();
            self.visit_block(id, collapse_empty, allow_leading, allow_trailing);
        } else {
            self.b.open(self.plus_two.clone());
            self.break_op(" ");
            self.scan(id);
            self.b.close();
        }
    }

    fn visit_statements(&mut self, stmts: &[Id]) {
        let mut first = true;
        self.drop_empty_declarations();
        let mut i = 0;
        while i < stmts.len() {
            let tree = stmts[i];
            i += 1;
            self.b.forced_break();
            if !first {
                self.b.blank_line_wanted(BlankLine::Preserve);
            }
            self.mark_for_partial_format();
            first = false;
            let fragments = self.variable_fragments(stmts, &mut i, tree);
            if !fragments.is_empty() {
                let dir =
                    self.can_local_have_horizontal_annotations(self.ast.var(fragments[0]).mods);
                self.visit_variables(&fragments, DeclKind::None, dir);
            } else {
                self.scan(tree);
            }
        }
    }

    fn visit_if(&mut self, id: Id) {
        self.sync(id);
        let mut exprs = Vec::new();
        let mut stmts = Vec::new();
        let mut node = id;
        loop {
            let Kind::If { cond, then, els } = self.k(node) else {
                unreachable!()
            };
            exprs.push(*cond);
            stmts.push(*then);
            match els {
                Some(e) if matches!(self.k(*e), Kind::If { .. }) => node = *e,
                _ => break,
            }
        }
        let Kind::If { els: last_else, .. } = self.k(node) else {
            unreachable!()
        };
        self.b.open(Self::zero());
        let mut after_first = false;
        let mut following_block = false;
        let n = exprs.len();
        for i in 0..n {
            if after_first {
                if following_block {
                    self.b.space();
                } else {
                    self.b.forced_break();
                }
                self.token("else");
                self.b.space();
            }
            self.token("if");
            self.b.space();
            self.token("(");
            self.b.header_start();
            self.scan(self.skip_paren(exprs[i]));
            self.b.header_end();
            self.token(")");
            let only_clause = n == 1 && last_else.is_none();
            let trailing_clauses = i < n - 1 || last_else.is_some();
            self.visit_statement(stmts[i], only_clause, true, trailing_clauses);
            following_block = matches!(self.k(stmts[i]), Kind::Block { .. });
            after_first = true;
        }
        if let Some(e) = last_else {
            if following_block {
                self.b.space();
            } else {
                self.b.forced_break();
            }
            self.token("else");
            self.visit_statement(*e, false, true, false);
        }
        self.b.close();
    }

    fn visit_for(&mut self, id: Id) {
        let Kind::For {
            init,
            cond,
            update,
            body,
        } = self.k(id)
        else {
            unreachable!()
        };
        self.sync(id);
        self.token("for");
        self.b.space();
        self.token("(");
        self.b.header_start();
        self.b.open(self.plus_four.clone());
        self.b.fence_comments();
        self.b.open(
            if init.len() > 1 && matches!(self.k(init[0]), Kind::ExprStmt { .. }) {
                self.plus_four.clone()
            } else {
                Self::zero()
            },
        );
        if !init.is_empty() {
            if self.ast.is_variable(init[0]) {
                let mut i = 1;
                let frags = self.variable_fragments(init, &mut i, init[0]);
                self.visit_variables(&frags, DeclKind::None, Dir::Horizontal);
            } else {
                let mut first = true;
                self.b.open(Self::zero());
                for &t in init {
                    if !first {
                        self.token(",");
                        self.break_op(" ");
                    }
                    let Kind::ExprStmt { expr } = self.k(t) else {
                        unreachable!()
                    };
                    self.scan(*expr);
                    first = false;
                }
                self.token(";");
                self.b.close();
            }
        } else {
            self.token(";");
        }
        self.b.close();
        self.break_op(" ");
        self.scan_opt(*cond);
        self.token(";");
        if !update.is_empty() {
            self.break_op(" ");
            self.b.open(if update.len() <= 1 {
                Self::zero()
            } else {
                self.plus_four.clone()
            });
            let mut first = true;
            for &u in update {
                if !first {
                    self.token(",");
                    self.break_fill(" ");
                }
                let Kind::ExprStmt { expr } = self.k(u) else {
                    unreachable!()
                };
                self.scan(*expr);
                first = false;
            }
            self.b.guess_token(";");
            self.b.close();
        } else {
            self.b.space();
        }
        self.b.close();
        self.b.header_end();
        self.token(")");
        self.visit_statement(*body, true, true, false);
    }

    fn visit_switch(&mut self, selector: Id, cases: &[Id]) {
        self.token("switch");
        self.b.space();
        self.token("(");
        self.b.header_start();
        self.scan(self.skip_paren(selector));
        self.b.header_end();
        self.token(")");
        self.b.space();
        self.token_break_trailing_comment("{", self.plus_two.clone());
        self.b.blank_line_wanted(BlankLine::No);
        self.b.open(self.plus_two.clone());
        let mut first = true;
        for &c in cases {
            if !first {
                self.b.blank_line_wanted(BlankLine::Preserve);
            }
            self.scan(c);
            first = false;
        }
        self.b.close();
        self.b.forced_break();
        self.b.blank_line_wanted(BlankLine::No);
        if !cases.is_empty() {
            self.mark_for_partial_format();
        }
        self.token_i("}", self.plus_four.clone());
    }

    fn visit_case(&mut self, id: Id) {
        let Kind::Case {
            labels,
            guard,
            rule,
            stmts,
            body,
        } = self.k(id)
        else {
            unreachable!()
        };
        self.sync(id);
        self.mark_for_partial_format();
        self.b.forced_break();
        let is_default = labels.len() == 1 && matches!(self.k(labels[0]), Kind::DefaultLabel);
        self.b.open(if *rule {
            self.plus_four.clone()
        } else {
            Self::zero()
        });
        if is_default {
            self.token_i("default", Self::zero());
        } else {
            self.token_i("case", Self::zero());
            self.b.open(Self::zero());
            self.b.space();
            let mut first = true;
            for &l in labels {
                if !first {
                    self.token(",");
                    self.break_op(" ");
                }
                self.scan(l);
                first = false;
            }
            self.b.close();
        }
        if let Some(g) = guard {
            self.break_fill(" ");
            self.token("when");
            self.b.space();
            self.scan(*g);
        }
        if !*rule {
            self.token(":");
            self.b.open(self.plus_two.clone());
            self.visit_statements(stmts);
            self.b.close();
            self.b.close();
        } else {
            self.b.space();
            self.token("-");
            self.token(">");
            let body = body.unwrap();
            if matches!(self.k(body), Kind::Block { .. }) {
                self.b.close();
                self.b.space();
                self.visit_block(body, true, false, false);
            } else {
                self.break_op(" ");
                self.scan(body);
                self.b.close();
            }
            self.b.guess_token(";");
        }
    }

    fn visit_try(&mut self, id: Id) {
        let Kind::Try {
            resources,
            block,
            catches,
            finally,
        } = self.k(id)
        else {
            unreachable!()
        };
        self.sync(id);
        self.b.open(Self::zero());
        self.token("try");
        self.b.space();
        if !resources.is_empty() {
            self.token("(");
            self.b.header_start();
            self.b.open(if resources.len() > 1 {
                self.plus_four.clone()
            } else {
                Self::zero()
            });
            self.b.fence_comments();
            let mut first = true;
            for &r in resources {
                if !first {
                    self.b.forced_break();
                }
                if let Kind::Variable(v) = self.k(r) {
                    let dir = self.field_annotation_direction(v.mods);
                    self.declare_one(
                        DeclKind::Parameter,
                        dir,
                        Some(v.mods),
                        v.ty,
                        &v.name,
                        "",
                        "=",
                        v.init,
                        None,
                        None,
                        None,
                    );
                } else {
                    self.scan(r);
                }
                if self.b.peek_is(";") {
                    self.token(";");
                    self.b.space();
                }
                first = false;
            }
            if self.b.peek_is(";") {
                self.token(";");
                self.b.space();
            }
            self.token(")");
            self.b.close();
            self.b.header_end();
            self.b.space();
        }
        let trailing = !catches.is_empty() || finally.is_some();
        self.visit_block(*block, !trailing, true, trailing);
        for (i, &c) in catches.iter().enumerate() {
            let trailing = i < catches.len() - 1 || finally.is_some();
            self.visit_catch_clause(c, trailing);
        }
        if let Some(f) = finally {
            self.b.space();
            self.token("finally");
            self.b.space();
            self.visit_block(*f, false, true, false);
        }
        self.b.close();
    }

    fn visit_catch_clause(&mut self, id: Id, allow_trailing_blank: bool) {
        let Kind::Catch { param, block } = self.k(id) else {
            unreachable!()
        };
        self.sync(id);
        self.b.space();
        self.token("catch");
        self.b.space();
        self.token("(");
        self.b.open(self.plus_four.clone());
        self.b.fence_comments();
        let v = self.ast.var(*param);
        if matches!(v.ty.map(|t| self.k(t)), Some(Kind::UnionType { .. })) {
            self.b.open(Self::zero());
            self.visit_union_type(*param);
            self.b.close();
        } else {
            self.break_fill("");
            self.b.open(Self::zero());
            self.scan(*param);
            self.b.close();
        }
        self.b.close();
        self.token(")");
        self.b.space();
        self.visit_block(*block, false, true, allow_trailing_blank);
    }

    fn visit_union_type(&mut self, decl: Id) {
        let v = self.ast.var(decl);
        let Kind::UnionType { alts } = self.k(v.ty.unwrap()) else {
            unreachable!()
        };
        self.b.open(Self::zero());
        self.sync(decl);
        self.visit_and_break_modifiers(v.mods, Dir::Horizontal, None);
        let mut first = true;
        for &t in &alts[..alts.len() - 1] {
            if !first {
                self.break_op(" ");
                self.token("|");
                self.b.space();
            }
            first = false;
            self.scan(t);
        }
        self.break_op(" ");
        self.token("|");
        self.b.space();
        let last = *alts.last().unwrap();
        self.declare_one(
            DeclKind::None,
            Dir::Horizontal,
            None,
            Some(last),
            &v.name,
            "",
            "=",
            v.init,
            None,
            None,
            None,
        );
        self.b.close();
    }

    // ---- lambdas ----

    fn visit_lambda(&mut self, id: Id) {
        let Kind::Lambda { params, body } = self.k(id) else {
            unreachable!()
        };
        self.sync(id);
        let statement_body = matches!(self.k(*body), Kind::Block { .. });
        let parens = self.b.peek_is("(");
        self.b.open(if parens {
            self.plus_four.clone()
        } else {
            Self::zero()
        });
        if parens {
            self.token("(");
        }
        let mut first = true;
        for &p in params {
            if !first {
                self.token(",");
                self.break_op(" ");
            }
            let dir = self.field_annotation_direction(self.ast.var(p).mods);
            self.visit_variables(&[p], DeclKind::None, dir);
            first = false;
        }
        if parens {
            self.token(")");
        }
        self.b.close();
        self.b.space();
        self.b.op("->");
        if let Some(hp) = self.hug_points.remove(&id) {
            self.b.hug_point(hp);
        }
        self.b.open(if statement_body {
            Self::zero()
        } else {
            self.plus_four.clone()
        });
        if statement_body {
            self.b.space();
            self.visit_block(*body, true, false, false);
        } else {
            self.break_op(" ");
            self.scan(*body);
        }
        self.b.close();
    }

    // ---- methods ----

    fn visit_method(&mut self, id: Id) {
        self.record_markdown_javadoc_position(id);
        self.sync(id);
        let m = self.ast.method(id);
        let all_annos = self.ast.mods(m.mods).1;
        let mut annotations: &[Id] = all_annos;
        let mut return_type_annotations: Vec<Id> = Vec::new();
        let is_record_constructor = m.compact_ctor;
        if !m.tparams.is_empty() && !annotations.is_empty() {
            let tp_start = self.start(m.tparams[0]);
            for i in 0..annotations.len() {
                if self.start(annotations[i]) > tp_start {
                    return_type_annotations = annotations[i..].to_vec();
                    annotations = &annotations[..i];
                    break;
                }
            }
        }
        let annotations = annotations.to_vec();
        let mut type_annotations = self.visit_modifiers(m.mods, &annotations, Dir::Vertical, None);
        if m.tparams.is_empty() && m.ret.is_some() {
            return_type_annotations = std::mem::take(&mut type_annotations);
        }
        let mut base_return_type = None;
        let mut dims: Option<std::collections::VecDeque<Vec<Id>>> = None;
        if let Some(r) = m.ret {
            let (base, d) = self.extract_dims(r, true);
            base_return_type = base;
            dims = Some(d.into());
        } else {
            self.vertical_annotations(&type_annotations);
            type_annotations = Vec::new();
        }
        self.b.open(self.plus_four.clone());
        let break_before_name = self.gen_sym();
        let break_before_type = self.gen_sym();
        self.b.open(Self::zero());
        {
            let mut after_first = false;
            if !type_annotations.is_empty() {
                self.visit_annotations(&type_annotations, false, false);
                after_first = true;
            }
            if !m.tparams.is_empty() {
                if after_first {
                    self.break_fill(" ");
                }
                self.token("<");
                self.type_parameters_rest(&m.tparams, self.plus_four.clone());
                after_first = true;
            }
            let mut opened = false;
            if let Some(base) = base_return_type {
                if after_first {
                    self.b
                        .break_op(BreakMode::Fill, " ", Indent::ZERO, Some(break_before_type));
                } else {
                    after_first = true;
                }
                self.b.open(Indent::make_if(
                    break_before_type,
                    &self.plus_four,
                    &Indent::ZERO,
                ));
                opened = true;
                self.b.open(Self::zero());
                if !return_type_annotations.is_empty() {
                    self.visit_annotations(&return_type_annotations, false, false);
                    self.break_op(" ");
                }
                self.scan(base);
                if let Some(d) = dims.as_mut() {
                    self.maybe_add_dims(&mut std::collections::VecDeque::new(), d);
                }
                self.b.close();
            }
            if after_first {
                self.b
                    .break_op(BreakMode::Fill, " ", Indent::ZERO, Some(break_before_name));
            }
            if !opened {
                self.b.open(Self::zero());
            }
            let name = if m.name == "<init>" {
                self.b.peek_token().unwrap_or("").to_string()
            } else {
                m.name.clone()
            };
            self.token(&name);
            if !is_record_constructor {
                self.token("(");
            }
            self.b.close();
        }
        self.b.close();
        self.b.open(Indent::make_if(
            break_before_name,
            &self.plus_four,
            &Indent::ZERO,
        ));
        self.b.open(Indent::make_if(
            break_before_type,
            &self.plus_four,
            &Indent::ZERO,
        ));
        self.b.open(Self::zero());
        {
            if !is_record_constructor {
                if !m.params.is_empty() || m.receiver.is_some() {
                    self.break_fill("");
                    self.visit_formals(m.receiver, &m.params);
                }
                self.token(")");
            }
            if let Some(d) = dims.as_mut() {
                self.maybe_add_dims(&mut std::collections::VecDeque::new(), d);
            }
            if !m.throws.is_empty() {
                self.break_fill(" ");
                self.b.open(self.plus_four.clone());
                self.token("throws");
                self.break_fill(" ");
                let mut first = true;
                for &t in &m.throws {
                    if !first {
                        self.token(",");
                        self.break_op(" ");
                    }
                    self.scan(t);
                    first = false;
                }
                self.b.close();
            }
            if let Some(dv) = m.default {
                self.b.space();
                self.token("default");
                if matches!(self.k(dv), Kind::NewArray { .. }) {
                    self.b.open(self.minus_four.clone());
                    self.b.space();
                    self.scan(dv);
                    self.b.close();
                } else {
                    self.b.open(Self::zero());
                    self.break_fill(" ");
                    self.scan(dv);
                    self.b.close();
                }
            }
        }
        self.b.close();
        self.b.close();
        self.b.close();
        if m.body.is_none() {
            self.token(";");
        } else {
            self.b.space();
            self.b.token_full(
                "{",
                true,
                self.plus_two.clone(),
                Some(self.plus_two.clone()),
                None,
            );
        }
        self.b.close();
        if let Some(body) = m.body {
            let Kind::Block { stmts, .. } = self.k(body) else {
                unreachable!()
            };
            if stmts.is_empty() {
                self.b.blank_line_wanted(BlankLine::No);
            } else {
                self.b.open(self.plus_two.clone());
                self.b.forced_break();
                self.b.blank_line_wanted(BlankLine::Preserve);
                self.visit_statements(stmts);
                self.b.close();
                self.b.forced_break();
                self.b.blank_line_wanted(BlankLine::No);
                self.mark_for_partial_format();
            }
            self.token_i("}", self.plus_two.clone());
        }
    }

    fn visit_formals(&mut self, receiver: Option<Id>, params: &[Id]) {
        if receiver.is_none() && params.is_empty() {
            return;
        }
        self.b.open(Self::zero());
        let mut first = true;
        if let Some(r) = receiver {
            let v = self.ast.var(r);
            self.declare_one(
                DeclKind::Parameter,
                Dir::Horizontal,
                Some(v.mods),
                v.ty,
                &v.name,
                "",
                "",
                None,
                if !params.is_empty() { Some(",") } else { None },
                v.name_expr,
                None,
            );
            first = false;
        }
        for (i, &p) in params.iter().enumerate() {
            if !first {
                self.break_op(" ");
            }
            self.visit_to_declare(
                DeclKind::Parameter,
                Dir::Horizontal,
                p,
                None,
                "=",
                if i < params.len() - 1 {
                    Some(",")
                } else {
                    None
                },
            );
            first = false;
        }
        self.b.close();
    }

    fn visit_to_declare(
        &mut self,
        kind: DeclKind,
        dir: Dir,
        node: Id,
        initializer: Option<Id>,
        equals: &str,
        trailing: Option<&str>,
    ) {
        self.sync(node);
        let v = self.ast.var(node);
        let (type_with_dims, ty) = match v.ty {
            Some(t) => {
                let (base, dims) = self.extract_dims(t, true);
                (Some((base, dims)), base)
            }
            None => (None, None),
        };
        self.declare_one(
            kind,
            dir,
            Some(v.mods),
            ty,
            &v.name,
            "",
            equals,
            initializer,
            trailing,
            None,
            type_with_dims,
        );
    }

    // ---- variables ----

    fn visit_variables(&mut self, fragments: &[Id], kind: DeclKind, dir: Dir) {
        if fragments.len() == 1 {
            let f = fragments[0];
            if kind == DeclKind::Field {
                self.record_markdown_javadoc_position(f);
            }
            let v = self.ast.var(f);
            let twd = v.ty.map(|t| self.extract_dims(t, true));
            self.declare_one(
                kind,
                dir,
                Some(v.mods),
                v.ty,
                &v.name,
                "",
                "=",
                v.init,
                Some(";"),
                None,
                twd,
            );
        } else {
            self.declare_many(fragments, dir);
        }
    }

    fn can_local_have_horizontal_annotations(&self, mods: Id) -> Dir {
        let annos = self.ast.mods(mods).1;
        let mut parameterless = 0;
        for &a in annos {
            if let Kind::Annotation { args, .. } = self.k(a) {
                if args.is_empty() {
                    parameterless += 1;
                }
            }
        }
        if parameterless <= 1 && parameterless == annos.len() {
            Dir::Horizontal
        } else {
            Dir::Vertical
        }
    }

    fn field_annotation_direction(&self, mods: Id) -> Dir {
        for &a in self.ast.mods(mods).1 {
            if let Kind::Annotation { args, .. } = self.k(a) {
                if !args.is_empty() {
                    return Dir::Vertical;
                }
            }
        }
        Dir::Horizontal
    }

    #[allow(clippy::too_many_arguments)]
    fn declare_one(
        &mut self,
        kind: DeclKind,
        dir: Dir,
        modifiers: Option<Id>,
        ty: Option<Id>,
        name: &str,
        op: &str,
        equals: &str,
        initializer: Option<Id>,
        trailing: Option<&str>,
        receiver_expression: Option<Id>,
        type_with_dims: Option<(Option<Id>, Vec<Vec<Id>>)>,
    ) -> i32 {
        let type_break = self.gen_sym();
        let vertical_annotation_break = self.gen_sym();
        let is_field = kind == DeclKind::Field;
        if is_field {
            self.b
                .blank_line_wanted(BlankLine::Conditional(vec![vertical_annotation_break]));
        }
        let mut dims: std::collections::VecDeque<Vec<Id>> = match &type_with_dims {
            Some((_, d)) => d.clone().into(),
            None => std::collections::VecDeque::new(),
        };
        let mut base_dims = 0;
        let (decl_mods, type_annos) = match modifiers {
            Some(m) => {
                let annos = self.ast.mods(m).1.to_vec();
                self.split_modifiers(m, &annos)
            }
            None => (Vec::new(), Vec::new()),
        };
        let has_decl_annotation = decl_mods.iter().any(|m| matches!(m, AnnoOrMod::Anno(_)));
        self.b
            .open(if kind == DeclKind::Parameter && has_decl_annotation {
                self.plus_four.clone()
            } else {
                Self::zero()
            });
        {
            let annotations = self.visit_split_modifiers(
                decl_mods,
                type_annos,
                dir,
                Some(vertical_annotation_break),
            );
            let is_var = self.b.peek_token() == Some("var")
                && (name != "var" || self.b.peek_token_at(1) == Some("var"));
            let has_type = ty.is_some() || is_var;
            self.b.open(if has_type {
                self.plus_four.clone()
            } else {
                Self::zero()
            });
            {
                self.b.open(Self::zero());
                {
                    self.b.open(Self::zero());
                    {
                        self.visit_annotations(&annotations, false, true);
                        if is_var {
                            self.token("var");
                        } else if let Some((Some(node), _)) = &type_with_dims {
                            self.scan(*node);
                            let total = dims.len();
                            self.b.open(self.plus_four.clone());
                            self.maybe_add_dims(&mut std::collections::VecDeque::new(), &mut dims);
                            self.b.close();
                            base_dims = (total - dims.len()) as i32;
                        } else {
                            self.scan_opt(ty);
                        }
                    }
                    self.b.close();
                    if has_type {
                        self.b
                            .break_op(BreakMode::Fill, " ", Indent::ZERO, Some(type_break));
                    }
                    self.b
                        .open(Indent::make_if(type_break, &self.plus_four, &Indent::ZERO));
                    if let Some(r) = receiver_expression {
                        self.scan(r);
                    } else {
                        self.variable_name(name);
                    }
                    self.b.op(op);
                }
                self.maybe_add_dims(&mut std::collections::VecDeque::new(), &mut dims);
                self.b.close();
            }
            self.b.close();
            if let Some(init) = initializer {
                self.b.space();
                self.token(equals);
                if matches!(self.k(init), Kind::NewArray { elem: None, .. }) {
                    self.b.open(self.minus_four.clone());
                    self.b.space();
                    // accept() does not update the tree path.
                    self.visit(init);
                    self.b.close();
                } else {
                    self.b
                        .open(Indent::make_if(type_break, &self.plus_four, &Indent::ZERO));
                    self.break_fill(" ");
                    self.scan(init);
                    self.b.close();
                }
            }
            if let Some(t) = trailing {
                if self.b.peek_is(t) {
                    self.b.guess_token(t);
                }
            }
            self.b.close();
        }
        self.b.close();
        if is_field {
            self.b
                .blank_line_wanted(BlankLine::Conditional(vec![vertical_annotation_break]));
        }
        base_dims
    }

    fn variable_name(&mut self, name: &str) {
        if name.is_empty() {
            self.token("_");
        } else {
            self.token(name);
        }
    }

    fn declare_many(&mut self, fragments: &[Id], dir: Dir) {
        self.b.open(Self::zero());
        let first_var = self.ast.var(fragments[0]);
        let mods = first_var.mods;
        let ty = first_var.ty.unwrap();
        self.visit_and_break_modifiers(mods, dir, None);
        self.b.open(self.plus_four.clone());
        self.b.open(Self::zero());
        let (base, dims0) = self.extract_dims(ty, true);
        let mut dims: std::collections::VecDeque<Vec<Id>> = dims0.into();
        self.scan_opt(base);
        let total = dims.len();
        self.maybe_add_dims(&mut std::collections::VecDeque::new(), &mut dims);
        let base_dims = total - dims.len();
        let mut first = true;
        for &f in fragments {
            if !first {
                self.token(",");
            }
            let fv = self.ast.var(f);
            let fdims = if first {
                self.extract_dims(fv.ty.unwrap(), true).1
            } else {
                let d = self.extract_dims(fv.ty.unwrap(), false).1;
                if base_dims > 0 {
                    d[..d.len() - base_dims].to_vec()
                } else {
                    d
                }
            };
            let mut dims: std::collections::VecDeque<Vec<Id>> = fdims.into();
            self.break_op(" ");
            self.b.open(Self::zero());
            self.maybe_add_dims(&mut std::collections::VecDeque::new(), &mut dims);
            self.variable_name(&fv.name);
            self.maybe_add_dims(&mut std::collections::VecDeque::new(), &mut dims);
            if let Some(init) = fv.init {
                self.b.space();
                self.token("=");
                self.b.open(self.plus_four.clone());
                self.break_op(" ");
                self.scan(init);
                self.b.close();
            }
            self.b.close();
            if first {
                self.b.close();
            }
            first = false;
        }
        self.b.close();
        self.token(";");
        self.b.close();
    }

    // ---- expressions ----

    fn visit_literal(&mut self, id: Id) {
        self.sync(id);
        let mut source = self.source(id);
        if source.starts_with("\"\"\"") {
            self.visit_text_block(source);
            return;
        }
        if source.starts_with('-') {
            self.token("-");
            source = text::java_trim(&source[1..]);
        }
        self.token(source);
    }

    fn visit_text_block(&mut self, source: &str) {
        let initial_lines = java_lines(source);
        let joined = initial_lines[1..].join("\n");
        let stripped = strip_indent(&joined);
        let stripped_lines = java_lines(&stripped);
        let last_line = stripped_lines.last().cloned().unwrap_or_default();
        let deindent = jlen(strip_trailing(initial_lines.last().unwrap())) == jlen(&last_line);
        if deindent {
            let n = (i32::MIN / self.im).wrapping_mul(self.im);
            self.b.break_indent(Indent::Const(n));
        }
        let mut lines = vec![strip_trailing(&initial_lines[0]).to_string()];
        if !stripped_lines.is_empty() {
            lines.extend(stripped_lines[..stripped_lines.len() - 1].iter().cloned());
        }
        let without = strip_trailing(&last_line[..last_line.len() - 3]).to_string();
        if !without.is_empty() {
            lines.push(format!("{without}\\"));
        }
        lines.push("\"\"\"".to_string());
        self.b.multiline_token(source, lines);
    }

    fn ambiguous_unary_operator(&self, op: UnaryOp, expr: Id) -> bool {
        if !matches!(op, UnaryOp::Minus | UnaryOp::Plus) {
            return false;
        }
        let tag = match self.k(expr) {
            Kind::Unary { op, .. } => Some(*op),
            Kind::Literal { .. } if self.source(expr).starts_with('-') => Some(UnaryOp::Minus),
            _ => None,
        };
        let Some(tag) = tag else { return false };
        if tag.is_postfix() {
            return false;
        }
        tag.name().starts_with(op.name())
    }

    fn visit_binary(&mut self, id: Id) {
        self.sync(id);
        let mut operands = Vec::new();
        let mut operators = Vec::new();
        let prec = self.precedence(id);
        self.walk_infix(prec, id, &mut operands, &mut operators);
        let mode = if self.has_only_short_items(&operands) {
            BreakMode::Fill
        } else {
            BreakMode::Unified
        };
        self.b.open(self.plus_four.clone());
        self.scan(operands[0]);
        for (i, op) in operators.iter().enumerate() {
            self.b.break_op(mode, " ", Indent::ZERO, None);
            self.b.op(op);
            self.b.space();
            self.scan(operands[i + 1]);
        }
        self.b.close();
    }

    fn precedence(&self, id: Id) -> u8 {
        match self.k(id) {
            Kind::Binary { op, .. } => crate::parser::precedence(op),
            _ => 0,
        }
    }

    fn walk_infix(
        &self,
        prec: u8,
        e: Id,
        operands: &mut Vec<Id>,
        operators: &mut Vec<&'static str>,
    ) {
        if let Kind::Binary { op, lhs, rhs } = self.k(e) {
            if self.precedence(e) == prec {
                self.walk_infix(prec, *lhs, operands, operators);
                operators.push(op);
                self.walk_infix(prec, *rhs, operands, operators);
                return;
            }
        }
        operands.push(e);
    }

    fn visit_new_class(&mut self, id: Id) {
        let Kind::NewClass {
            encl,
            targs,
            clazz,
            args,
            body,
        } = self.k(id)
        else {
            unreachable!()
        };
        self.sync(id);
        self.b.open(Self::zero());
        if let Some(e) = encl {
            self.scan(*e);
            self.b.break_unified("");
            self.token(".");
        }
        self.token("new");
        self.b.space();
        self.add_type_arguments(targs, self.plus_four.clone());
        if let Some(body) = body {
            let bmods = self.ast.class(*body).mods;
            let annos = self.ast.mods(bmods).1.to_vec();
            let annotations = self.visit_modifiers(bmods, &annos, Dir::Horizontal, None);
            self.visit_annotations(&annotations, false, true);
            self.do_not_hug(id);
        }
        self.scan(*clazz);
        self.add_arguments(args, self.plus_four.clone(), Self::zero());
        self.b.close();
        if let Some(body) = body {
            let members = &self.ast.class(*body).members;
            self.add_body_declarations(members, true, true);
        }
    }

    fn method_name(&self, call: Id) -> &'a str {
        let Kind::MethodCall { select, .. } = self.k(call) else {
            unreachable!()
        };
        match self.k(*select) {
            Kind::Select { name, .. } => name,
            Kind::Ident { name } => name,
            _ => "",
        }
    }

    fn method_receiver(&self, call: Id) -> Option<Id> {
        let Kind::MethodCall { select, .. } = self.k(call) else {
            unreachable!()
        };
        match self.k(*select) {
            Kind::Select { expr, .. } => Some(*expr),
            _ => None,
        }
    }

    fn handle_log_statement(&mut self, id: Id) -> bool {
        let name = self.method_name(id);
        if name != "log" && name != "logVarargs" {
            return false;
        }
        let mut parts = std::collections::VecDeque::new();
        let mut curr = Some(id);
        while let Some(c) = curr {
            if !matches!(self.k(c), Kind::MethodCall { .. }) {
                break;
            }
            parts.push_front(c);
            if !LOG_METHODS.contains(&self.method_name(c)) {
                return false;
            }
            curr = self.method_receiver(c);
        }
        let Some(c) = curr else { return false };
        if !matches!(self.k(c), Kind::Ident { .. }) {
            return false;
        }
        parts.push_front(c);
        let items: Vec<Id> = parts.into();
        let n = items.len();
        self.visit_dot_with_prefix(&items, false, &[n - 1], BreakMode::Fill);
        true
    }

    fn array_base(&self, mut e: Id) -> Id {
        while let Kind::ArrayAccess { expr, .. } = self.k(e) {
            e = *expr;
        }
        e
    }

    fn array_indices(&self, mut e: Id) -> Vec<Id> {
        let mut v = Vec::new();
        while let Kind::ArrayAccess { expr, index } = self.k(e) {
            v.push(*index);
            e = *expr;
        }
        v
    }

    fn visit_dot(&mut self, node0: Id) {
        let mut node = Some(node0);
        let mut stack: std::collections::VecDeque<Id> = std::collections::VecDeque::new();
        loop {
            let n = node.unwrap();
            stack.push_front(n);
            let base = self.array_base(n);
            match self.k(base) {
                Kind::Select { expr, .. } => node = Some(*expr),
                Kind::MethodCall { .. } => node = self.method_receiver(base),
                Kind::Ident { .. } => {
                    node = None;
                    break;
                }
                _ => {
                    node = Some(stack.pop_front().unwrap());
                    break;
                }
            }
            if node.is_none() {
                break;
            }
        }
        let items: Vec<Id> = stack.iter().copied().collect();
        let mut need_dot = false;
        if let Some(n) = node {
            let nb = self.array_base(n);
            if matches!(self.k(nb), Kind::NewClass { body: Some(_), .. }) {
                self.b.open(Self::zero());
                self.scan(nb);
                self.token(".");
            } else {
                self.b.open(self.plus_four.clone());
                if !stack.is_empty() {
                    self.do_not_hug(n);
                }
                self.scan(nb);
                self.b.break_unified("");
                need_dot = true;
            }
            let indices = self.array_indices(n);
            self.format_array_indices(indices);
            if stack.is_empty() {
                self.b.close();
                return;
            }
        }
        let mut prefixes: Vec<usize> = Vec::new();
        let names = self.simple_names(&items);
        if let Some(p) = type_prefix_length(&names) {
            prefixes.push(p);
        }
        let mut invocation_count = 0;
        let mut first_invocation_index: i64 = -1;
        for (i, &e) in items.iter().enumerate() {
            if matches!(self.k(e), Kind::MethodCall { .. }) {
                if i > 0 || node.is_some() {
                    invocation_count += 1;
                }
                if first_invocation_index < 0 {
                    first_invocation_index = i as i64;
                }
            }
        }
        if invocation_count == 1 && first_invocation_index > 0 {
            let f = first_invocation_index as usize;
            if !prefixes.contains(&f) {
                prefixes.push(f);
            }
        }
        if prefixes.is_empty() {
            if let Kind::Ident { name } = self.k(items[0]) {
                if name == "this" || name == "super" {
                    prefixes.push(1);
                }
            }
        }
        let stream_prefixes: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|&(_, &e)| {
                matches!(self.k(e), Kind::MethodCall { .. })
                    && matches!(
                        self.method_name(e),
                        "stream" | "parallelStream" | "toBuilder"
                    )
            })
            .map(|(i, _)| i)
            .collect();
        for &p in &stream_prefixes {
            if !prefixes.contains(&p) {
                prefixes.push(p);
            }
        }
        if !prefixes.is_empty() {
            let mode = if stream_prefixes.is_empty() {
                BreakMode::Fill
            } else {
                BreakMode::Unified
            };
            self.visit_dot_with_prefix(&items, need_dot, &prefixes, mode);
        } else {
            self.visit_regular_dot(&items, need_dot);
        }
        if node.is_some() {
            self.b.close();
        }
    }

    fn visit_regular_dot(&mut self, items: &[Id], mut need_dot: bool) {
        let trailing_dereferences = items.len() > 1;
        let need_dot0 = need_dot;
        if !need_dot0 {
            self.b.open(self.plus_four.clone());
        }
        let min_length = self.im * 4;
        let mut length = if need_dot0 { min_length } else { 0 };
        let mut has_broken = need_dot0;
        for (i, &e) in items.iter().enumerate() {
            if need_dot {
                if length > min_length {
                    self.b.break_unified("");
                    has_broken = true;
                }
                self.token(".");
                length += 1;
            }
            if !has_broken && i < items.len() - 1 {
                self.do_not_hug(e);
            }
            let ind = if trailing_dereferences {
                Self::zero()
            } else {
                self.minus_four.clone()
            };
            if !self.fill_first_argument(e, items, ind) {
                let tyarg_tag = self.gen_sym();
                self.dot_expression_up_to_args(e, Some(tyarg_tag));
                let tyarg_indent = Indent::make_if(tyarg_tag, &self.plus_four, &Indent::ZERO);
                let indent = if trailing_dereferences || need_dot {
                    self.plus_four.clone()
                } else {
                    Self::zero()
                };
                let hugged = if !has_broken && i < items.len() - 1 {
                    self.plus_four.clone()
                } else {
                    Self::zero()
                };
                self.dot_expression_args_and_paren(e, tyarg_indent, indent, hugged);
            }
            length += self.length(e);
            need_dot = true;
        }
        if !need_dot0 {
            self.b.close();
        }
    }

    fn fill_first_argument(&mut self, e: Id, items: &[Id], indent: Indent) -> bool {
        if items.len() < 2 {
            return false;
        }
        let Kind::MethodCall {
            targs,
            select,
            args,
        } = self.k(e)
        else {
            return false;
        };
        let name = self.method_name(e);
        if !matches!(self.k(*select), Kind::Ident { .. })
            || jlen(name) > 4
            || !targs.is_empty()
            || args.len() != 1
            || self.is_huggable(args[0])
        {
            return false;
        }
        self.b.open(Self::zero());
        self.b.open(indent);
        self.token(name);
        self.token("(");
        self.scan(args[0]);
        self.b.close();
        self.token(")");
        self.b.close();
        true
    }

    fn visit_dot_with_prefix(
        &mut self,
        items: &[Id],
        mut need_dot: bool,
        prefixes: &[usize],
        prefix_fill_mode: BreakMode,
    ) {
        let last_prefix = *prefixes.last().unwrap();
        let trailing_dereferences = !prefixes.is_empty() && last_prefix < items.len() - 1;
        self.b.open(self.plus_four.clone());
        for _ in 0..prefixes.len() {
            self.b.open(Self::zero());
        }
        let mut sorted: Vec<usize> = prefixes.to_vec();
        sorted.sort();
        sorted.dedup();
        let mut unconsumed: std::collections::VecDeque<usize> = sorted.into();
        let need_dot0 = need_dot;
        let name_tag = self.gen_sym();
        for (i, &e) in items.iter().enumerate() {
            if !need_dot0 && (i == 0 || prefixes.contains(&i)) && i < items.len() - 1 {
                self.do_not_hug(e);
            }
            if need_dot {
                let mode = if !unconsumed.is_empty() && i <= *unconsumed.front().unwrap() {
                    prefix_fill_mode
                } else {
                    BreakMode::Unified
                };
                self.b.break_op(mode, "", Indent::ZERO, Some(name_tag));
                self.token(".");
            }
            let tyarg_tag = self.gen_sym();
            self.dot_expression_up_to_args(e, Some(tyarg_tag));
            if unconsumed.front() == Some(&i) {
                self.b.close();
                unconsumed.pop_front();
            }
            let tyarg_indent = Indent::make_if(tyarg_tag, &self.plus_four, &Indent::ZERO);
            let td = if trailing_dereferences {
                self.plus_four.clone()
            } else {
                Self::zero()
            };
            let args_indent = Indent::make_if(name_tag, &self.plus_four, &td);
            let hugged = Indent::make_if(name_tag, &Indent::ZERO, &td);
            self.dot_expression_args_and_paren(e, tyarg_indent, args_indent, hugged);
            need_dot = true;
        }
        self.b.close();
    }

    fn simple_names(&self, items: &[Id]) -> Vec<&'a str> {
        let mut v = Vec::new();
        for &e in items {
            let is_array = matches!(self.k(e), Kind::ArrayAccess { .. });
            let e = self.array_base(e);
            match self.k(e) {
                Kind::Select { name, .. } => v.push(name.as_str()),
                Kind::Ident { name } => v.push(name.as_str()),
                Kind::MethodCall { .. } => {
                    v.push(self.method_name(e));
                    break;
                }
                _ => break,
            }
            if is_array {
                break;
            }
        }
        v
    }

    fn dot_expression_up_to_args(&mut self, e: Id, tyarg_tag: Option<TagId>) {
        let e = self.array_base(e);
        match self.k(e) {
            Kind::Select { name, .. } => self.token(name),
            Kind::MethodCall { targs, .. } => {
                if !targs.is_empty() {
                    self.b.open(self.plus_four.clone());
                    self.add_type_arguments(targs, Self::zero());
                    self.b
                        .break_op(BreakMode::Unified, "", Indent::ZERO, tyarg_tag);
                    self.b.close();
                }
                let n = self.method_name(e);
                self.token(n);
            }
            Kind::Ident { name } => self.token(name),
            _ => self.scan(e),
        }
    }

    fn dot_expression_args_and_paren(
        &mut self,
        e: Id,
        tyarg_indent: Indent,
        indent: Indent,
        hugged: Indent,
    ) {
        let indices = self.array_indices(e);
        let e = self.array_base(e);
        if let Kind::MethodCall { args, .. } = self.k(e) {
            self.b.open(tyarg_indent);
            self.add_arguments(args, indent, hugged);
            self.b.close();
        }
        self.format_array_indices(indices);
    }

    fn format_array_indices(&mut self, mut indices: Vec<Id>) {
        if indices.is_empty() {
            return;
        }
        self.b.open(Self::zero());
        while let Some(i) = indices.pop() {
            self.token("[");
            self.break_fill("");
            self.scan(i);
            self.token("]");
        }
        self.b.close();
    }

    fn add_type_arguments(&mut self, targs: &[Id], indent: Indent) {
        if targs.is_empty() {
            return;
        }
        self.token("<");
        self.b.open(indent);
        self.b.fence_comments();
        let mut first = true;
        for &t in targs {
            if !first {
                self.token(",");
                self.break_fill(" ");
            }
            self.scan(t);
            first = false;
        }
        self.b.close();
        self.token(">");
    }

    fn is_huggable(&self, e: Id) -> bool {
        matches!(self.k(e), Kind::Lambda { .. })
    }

    fn can_hug_only_argument(&self, args: &[Id]) -> bool {
        args.len() == 1 && self.is_huggable(args[0]) && !self.not_huggable.contains(&args[0])
    }

    fn has_hugged_block_lambda(&self, args: &[Id]) -> bool {
        args.len() == 1
            && matches!(self.k(args[0]), Kind::Lambda { body, .. } if matches!(self.k(*body), Kind::Block { .. }))
    }

    fn do_not_hug(&mut self, call: Id) {
        let args: &[Id] = match self.k(self.array_base(call)) {
            Kind::MethodCall { args, .. } => args,
            Kind::NewClass { args, .. } => args,
            _ => &[],
        };
        if self.has_hugged_block_lambda(args) {
            self.not_huggable.insert(args[0]);
        }
    }

    fn add_arguments(&mut self, args: &[Id], indent: Indent, hugged_indent: Indent) {
        let tabular = args.len() % 2 == 0 && self.arguments_are_tabular(args) == 2;
        let hug = self.can_hug_only_argument(args);
        if hug {
            let arg = args[0];
            let hp = match self.hug_points.get(&arg) {
                Some(&p) => p,
                None => {
                    let p = self.b.new_hug_point();
                    self.hug_points.insert(arg, p);
                    p
                }
            };
            let hi = if self.has_hugged_block_lambda(args) {
                Self::zero()
            } else {
                hugged_indent
            };
            self.b.open_huggable(indent, hi, hp, true);
        } else {
            self.b.open(indent);
        }
        self.token("(");
        if !args.is_empty() {
            if tabular {
                self.b.forced_break();
                self.b.open(Self::zero());
                let mut first = true;
                let mut i = 0;
                while i + 1 < args.len() {
                    if !first {
                        self.token(",");
                        self.b.forced_break();
                    }
                    self.b.open(self.plus_four.clone());
                    self.scan(args[i]);
                    self.token(",");
                    self.break_op(" ");
                    self.scan(args[i + 1]);
                    self.b.close();
                    first = false;
                    i += 2;
                }
                self.b.close();
            } else if self.is_format_method(args) {
                self.b.break_unified("");
                self.b.open(Self::zero());
                self.scan(args[0]);
                self.token(",");
                self.break_op(" ");
                self.b.open(Self::zero());
                self.arg_list(&args[1..], false);
                self.b.close();
                self.b.close();
            } else {
                self.b.break_unified("");
                self.arg_list(args, hug);
            }
        }
        self.token(")");
        self.b.close();
    }

    fn arg_list(&mut self, args: &[Id], hug: bool) {
        if hug {
            self.b.open_hugged_arguments();
        } else {
            self.b.open(Self::zero());
        }
        let mode = if self.has_only_short_items(args) {
            BreakMode::Fill
        } else {
            BreakMode::Unified
        };
        let mut first = true;
        for &a in args {
            if !first {
                self.token(",");
                self.b.break_op(mode, " ", Indent::ZERO, None);
            }
            self.scan(a);
            first = false;
        }
        self.b.close();
    }

    fn is_format_method(&self, args: &[Id]) -> bool {
        if args.len() < 2 {
            return false;
        }
        let mut string_literal = true;
        let mut format_string = false;
        self.scan_string_concat(args[0], &mut string_literal, &mut format_string);
        string_literal && format_string
    }

    fn scan_string_concat(&self, e: Id, string_literal: &mut bool, format_string: &mut bool) {
        match self.k(e) {
            Kind::Literal {
                lit: LitKind::String,
            } => {
                let s = self.source(e);
                if has_format_specifier(s) {
                    *format_string = true;
                }
            }
            Kind::Binary { op: "+", lhs, rhs } => {
                self.scan_string_concat(*lhs, string_literal, format_string);
                self.scan_string_concat(*rhs, string_literal, format_string);
            }
            _ => *string_literal = false,
        }
    }

    fn actual_column(&self, e: Id) -> Option<usize> {
        let p = self.b.actual_start_column(self.start(e));
        self.b.input.column_at(p)
    }

    fn arguments_are_tabular(&self, args: &[Id]) -> i32 {
        if args.is_empty() {
            return -1;
        }
        let mut rows: Vec<Vec<Id>> = Vec::new();
        let mut it = 0;
        let start0 = self.actual_column(args[0]);
        {
            let mut row = vec![args[it]];
            it += 1;
            while it < args.len() && self.actual_column(args[it]) > start0 {
                row.push(args[it]);
                it += 1;
            }
            if it >= args.len() {
                return -1;
            }
            if self.row_length(&row) <= 1 {
                return -1;
            }
            rows.push(row);
        }
        while it < args.len() {
            let start = self.actual_column(args[it]);
            if start != start0 {
                return -1;
            }
            let mut row = vec![args[it]];
            it += 1;
            while it < args.len() && self.actual_column(args[it]) > start0 {
                row.push(args[it]);
                it += 1;
            }
            rows.push(row);
        }
        let size0 = rows[0].len();
        if !self.expressions_are_parallel(&rows, 0, rows.len()) {
            return -1;
        }
        for i in 1..size0 {
            if !self.expressions_are_parallel(&rows, i, rows.len() / 2 + 1) {
                return -1;
            }
        }
        if rows.len() == 2 {
            return if size0 == rows[1].len() {
                size0 as i32
            } else {
                -1
            };
        }
        for r in &rows[1..rows.len() - 1] {
            if size0 != r.len() {
                return -1;
            }
        }
        if size0 < rows.last().unwrap().len() {
            return -1;
        }
        size0 as i32
    }

    fn row_length(&self, row: &[Id]) -> usize {
        let mut size = 0;
        for &t in row {
            match self.k(t) {
                Kind::NewArray {
                    inits: Some(inits), ..
                } => size += self.row_length(inits),
                _ => size += 1,
            }
        }
        size
    }

    fn expressions_are_parallel(&self, rows: &[Vec<Id>], column: usize, at_least: usize) -> bool {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for row in rows {
            if column >= row.len() {
                continue;
            }
            let e = row[column];
            let key = match self.k(e) {
                Kind::Unary { expr, .. } => self.tree_kind(*expr),
                _ => self.tree_kind(e),
            };
            *counts.entry(key).or_insert(0) += 1;
        }
        counts.values().any(|&c| c >= at_least)
    }

    /// javac Tree.Kind name for comparisons.
    fn tree_kind(&self, e: Id) -> String {
        match self.k(e) {
            Kind::Literal { lit } => format!("Literal{lit:?}"),
            Kind::Binary { op, .. } => format!("Binary{op}"),
            Kind::CompoundAssign { op, .. } => format!("Compound{op}"),
            Kind::Unary { op, .. } => format!("Unary{op:?}"),
            Kind::Wildcard { kind, .. } => format!("Wildcard{kind:?}"),
            k => format!("{:?}", std::mem::discriminant(k)),
        }
    }
}

fn has_format_specifier(s: &str) -> bool {
    if s.contains('%') {
        return true;
    }
    let b = s.as_bytes();
    (0..b.len().saturating_sub(2))
        .any(|i| b[i] == b'{' && b[i + 1].is_ascii_digit() && b[i + 2] == b'}')
}

fn is_modifier(token: &str, flags: u32) -> bool {
    if flags == 0 {
        return false;
    }
    let f = match token {
        "sealed" => flags::SEALED | flags::NON_SEALED,
        "non" | "-" => flags::NON_SEALED,
        _ => flags::from_keyword(token),
    };
    f != 0 && flags & f != 0
}

/// Java `String.lines()`.
pub fn java_lines(s: &str) -> Vec<String> {
    let mut v: Vec<String> = text::lines_with_terminators(s)
        .into_iter()
        .map(|l| {
            let n = text::line_ending(l).map(|e| e.len()).unwrap_or(0);
            l[..l.len() - n].to_string()
        })
        .collect();
    if v.is_empty() && !s.is_empty() {
        v.push(s.to_string());
    }
    v
}

fn is_jws(c: char) -> bool {
    text::is_java_whitespace(c)
}

pub fn strip_trailing(s: &str) -> &str {
    s.trim_end_matches(is_jws)
}

/// Java `String.stripIndent()`.
pub fn strip_indent(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let last = s.chars().last().unwrap();
    let opt_out = last == '\n' || last == '\r';
    let lines = java_lines(s);
    let outdent = if opt_out {
        0
    } else {
        let mut outdent = usize::MAX;
        for l in &lines {
            let lead = l.chars().take_while(|&c| is_jws(c)).count();
            if lead != l.chars().count() {
                outdent = outdent.min(lead);
            }
        }
        let last_line = lines.last().unwrap();
        if last_line.chars().all(is_jws) {
            outdent = outdent.min(last_line.chars().count());
        }
        outdent
    };
    let mut out = Vec::new();
    for l in &lines {
        let chars: Vec<char> = l.chars().collect();
        let first = chars.iter().take_while(|&&c| is_jws(c)).count();
        let mut last = chars.len();
        while last > 0 && is_jws(chars[last - 1]) {
            last -= 1;
        }
        if first > last || first == chars.len() {
            out.push(String::new());
            continue;
        }
        let inc = outdent.min(first);
        out.push(chars[inc..last].iter().collect());
    }
    let mut r = out.join("\n");
    if opt_out {
        r.push('\n');
    }
    r
}

/// TypeNameClassifier.typePrefixLength.
pub fn type_prefix_length(parts: &[&str]) -> Option<usize> {
    #[derive(PartialEq, Clone, Copy)]
    enum S {
        Start,
        Type,
        FirstStatic,
        Reject,
        Ambiguous,
    }
    #[derive(Clone, Copy)]
    enum F {
        Upper,
        Lower,
        UpperCamel,
        LowerCamel,
    }
    fn from(name: &str) -> F {
        let mut first_upper = false;
        let mut has_upper = false;
        let mut has_lower = false;
        let mut first = true;
        for c in name.chars() {
            if !c.is_alphabetic() {
                continue;
            }
            if first {
                first_upper = c.is_uppercase();
                first = false;
            }
            has_upper |= c.is_uppercase();
            has_lower |= c.is_lowercase();
        }
        if first_upper {
            if has_lower || jlen(name) == 1 {
                F::UpperCamel
            } else {
                F::Upper
            }
        } else if has_upper {
            F::LowerCamel
        } else {
            F::Lower
        }
    }
    let mut state = S::Start;
    let mut type_length = None;
    for (i, p) in parts.iter().enumerate() {
        let f = from(p);
        state = match state {
            S::Start => match f {
                F::Upper => S::Ambiguous,
                F::LowerCamel => S::Reject,
                F::Lower => S::Start,
                F::UpperCamel => S::Type,
            },
            S::Type => match f {
                F::UpperCamel => S::Type,
                _ => S::FirstStatic,
            },
            S::FirstStatic | S::Reject => S::Reject,
            S::Ambiguous => match f {
                F::Upper => S::Ambiguous,
                F::LowerCamel | F::Lower => S::Reject,
                F::UpperCamel => S::Type,
            },
        };
        if state == S::Reject {
            break;
        }
        if state == S::Type || state == S::FirstStatic {
            type_length = Some(i);
        }
    }
    type_length
}
