// Copyright 2015 Google Inc. Licensed under the Apache License, Version 2.0.
// Port of com.google.googlejavaformat.java.{ImportOrderer, RemoveUnusedImports}.

use crate::ast::*;
use crate::input::{self, Tok};
use crate::lexer::{self, RawKind};
use crate::output::Replacement;
use crate::{FormatError, Style, parser, text};
use std::collections::{BTreeMap, HashSet};

// ---- ImportOrderer ----

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum ImportType {
    Static,
    Module,
    Normal,
}

struct Import {
    imported: String,
    trailing: String,
    ty: ImportType,
}

impl Import {
    fn top_level(&self) -> &str {
        self.imported.split('.').next().unwrap()
    }
    fn is_android(&self) -> bool {
        [
            "android.",
            "androidx.",
            "dalvik.",
            "libcore.",
            "com.android.",
        ]
        .iter()
        .any(|p| self.imported.starts_with(p))
    }
    fn is_java(&self) -> bool {
        matches!(self.top_level(), "java" | "javax")
    }
    fn is_third_party(&self) -> bool {
        !(self.is_android() || self.is_java())
    }
    fn render(&self, sep: &str) -> String {
        let mut sb = String::from("import ");
        match self.ty {
            ImportType::Static => sb.push_str("static "),
            ImportType::Module => sb.push_str("module "),
            ImportType::Normal => {}
        }
        sb.push_str(&self.imported);
        sb.push(';');
        if self.trailing.trim().is_empty() {
            sb.push_str(sep);
        } else {
            sb.push_str(&self.trailing);
        }
        sb
    }
}

/// Lexes up to (not including) the first `class`, `interface` or `enum` keyword
/// (JavaInput.buildToks with stop tokens). Lexing errors yield just the EOF tok.
fn toks_until_class(src: &str) -> Vec<Tok> {
    let raw = match lexer::lex(src) {
        Ok(r) => r,
        Err(_) => return vec![eof(0)],
    };
    let mut end = src.len();
    for t in &raw {
        if t.kind == RawKind::Ident
            && matches!(&src[t.start..t.end], "class" | "interface" | "enum")
        {
            end = t.start;
            break;
        }
    }
    match input::build_toks(&src[..end]) {
        Ok(t) => t,
        Err(_) => vec![eof(0)],
    }
}

fn eof(pos: usize) -> Tok {
    Tok {
        index: 0,
        text: String::new(),
        position: pos,
        column: 0,
        is_token: true,
    }
}

pub fn find_import_order_replacements(
    text: &str,
    style: Style,
) -> Result<Vec<Replacement>, FormatError> {
    let toks = toks_until_class(text);
    let sep = text::guess_line_separator(text);
    let tok_at = |i: usize| toks.get(i).map(|t| t.text.as_str()).unwrap_or("");
    let is_ident = |i: usize| {
        tok_at(i)
            .chars()
            .next()
            .is_some_and(text::is_java_identifier_start)
    };
    let is_space = |i: usize| {
        tok_at(i)
            .chars()
            .next()
            .is_some_and(|c| " \t\x0c".contains(c))
    };
    let is_newline = |i: usize| toks.get(i).is_some_and(|t| t.is_newline());
    let is_slash_slash = |i: usize| toks.get(i).is_some_and(|t| t.is_slash_slash_comment());
    let find_ident = |start: usize| {
        (start..toks.len()).find(|&i| {
            is_ident(i) && matches!(tok_at(i), "import" | "class" | "interface" | "enum")
        })
    };

    let Some(first_import) = find_ident(0) else {
        return Ok(Vec::new());
    };
    if tok_at(first_import) != "import" {
        return Ok(Vec::new());
    }
    let unindented = if first_import > 0 && is_space(first_import - 1) {
        first_import - 1
    } else {
        first_import
    };

    // scanImports
    let mut i = first_import;
    let mut after_last_import = i;
    let mut imports: BTreeMap<(ImportType, u8, u8, u8, String), Import> = BTreeMap::new();
    while i < toks.len() && tok_at(i) == "import" {
        i += 1;
        if is_space(i) {
            i += 1;
        }
        let ty = match tok_at(i) {
            "static" => ImportType::Static,
            "module" => ImportType::Module,
            _ => ImportType::Normal,
        };
        if ty != ImportType::Normal {
            i += 1;
            if is_space(i) {
                i += 1;
            }
        }
        if !is_ident(i) {
            return Err(FormatError::new(format!(
                "Unexpected token after import: {}",
                tok_at(i)
            )));
        }
        let mut imported = String::new();
        loop {
            imported.push_str(tok_at(i));
            i += 1;
            if tok_at(i) != "." {
                break;
            }
            imported.push('.');
            i += 1;
            if tok_at(i) == "*" {
                imported.push('*');
                i += 1;
                break;
            } else if !is_ident(i) {
                return Err(FormatError::new(format!(
                    "Could not parse imported name, at: {}",
                    tok_at(i)
                )));
            }
        }
        if is_space(i) {
            i += 1;
        }
        if tok_at(i) != ";" {
            return Err(FormatError::new("Expected ; after import"));
        }
        while tok_at(i) == ";" {
            i += 1;
        }
        let mut trailing = String::new();
        if is_space(i) {
            trailing.push_str(tok_at(i));
            i += 1;
        }
        if is_newline(i) {
            trailing.push_str(tok_at(i));
            i += 1;
        }
        while is_slash_slash(i) {
            trailing.push_str(tok_at(i));
            i += 1;
            if is_newline(i) {
                trailing.push_str(tok_at(i));
                i += 1;
            }
        }
        while tok_at(i) == ";" {
            i += 1;
        }
        let imp = Import {
            imported,
            trailing,
            ty,
        };
        let key = match style {
            Style::Google => (imp.ty, 0, 0, 0, imp.imported.clone()),
            Style::Aosp => (
                imp.ty,
                (!imp.is_android()) as u8,
                (!imp.is_third_party()) as u8,
                (!imp.is_java()) as u8,
                imp.imported.clone(),
            ),
        };
        imports.entry(key).or_insert(imp);
        after_last_import = i;
        while is_newline(i) || is_space(i) {
            i += 1;
        }
    }
    if let Some(later) = find_ident(after_last_import) {
        if tok_at(later) == "import" {
            return Err(FormatError::new(
                "Imports not contiguous (perhaps a comment separates them?)",
            ));
        }
    }
    let start = toks[unindented].position;
    let mut replacement = String::new();
    let prefix = &text[..start];
    if !prefix.is_empty() && text::line_ending(prefix).is_none() {
        replacement.push_str(sep);
        replacement.push_str(sep);
    }
    let list: Vec<&Import> = imports.values().collect();
    let mut prev = list[0];
    for &curr in &list {
        let blank = match style {
            Style::Google => prev.ty != curr.ty,
            Style::Aosp => {
                prev.ty != curr.ty
                    || (prev.is_android() && !curr.is_android())
                    || prev.top_level() != curr.top_level()
            }
        };
        if blank {
            replacement.push_str(sep);
        }
        replacement.push_str(&curr.render(sep));
        prev = curr;
    }
    let after_pos = if after_last_import < toks.len() {
        toks[after_last_import].position
    } else {
        text.len()
    };
    let after_text = &text[after_pos..];
    let trimmed = after_text.trim_start_matches(text::is_whitespace);
    let end = after_pos + (after_text.len() - trimmed.len());
    if end < text.len() {
        replacement.push_str(sep);
    }
    if replacement == text[start..end] {
        return Ok(Vec::new());
    }
    Ok(vec![Replacement {
        start,
        end,
        text: replacement,
    }])
}

// ---- RemoveUnusedImports ----

pub fn find_unused_imports(contents: &str) -> Result<Vec<Replacement>, FormatError> {
    let toks = input::build_toks(contents)?;
    let ast = parser::parse(contents, &toks)?;
    let Kind::CompilationUnit { pkg, imports, .. } = ast.kind(ast.root) else {
        return Ok(Vec::new());
    };
    if imports.is_empty() {
        return Ok(Vec::new());
    }
    let mut used: HashSet<&str> = HashSet::new();
    let mut decls: Vec<Id> = Vec::new();
    collect(&ast, ast.root, &mut used, &mut decls, false);
    let mut used_in_javadoc: HashSet<String> = HashSet::new();
    let mut seen_doc = HashSet::new();
    for d in decls {
        if let Some(doc) = doc_comment_before(&toks, ast.start(d)) {
            if seen_doc.insert(doc) {
                javadoc_references(&toks[doc].text, &mut used_in_javadoc);
            }
        }
    }
    let pkg_name = pkg.map(|p| match ast.kind(p) {
        Kind::Package { name, .. } => qualified(&ast, *name),
        _ => String::new(),
    });
    let sep = text::guess_line_separator(contents);
    let mut reps = Vec::new();
    for &imp in imports {
        let Kind::Import {
            is_module, name, ..
        } = ast.kind(imp)
        else {
            continue;
        };
        if *is_module {
            continue;
        }
        let Kind::Select { expr, name: simple } = ast.kind(*name) else {
            continue;
        };
        let qualifier = qualified(&ast, *expr);
        let unused = if qualifier == "java.lang" || pkg_name.as_deref() == Some(qualifier.as_str())
        {
            true
        } else if simple == "*" {
            false
        } else {
            !used.contains(simple.as_str()) && !used_in_javadoc.contains(simple)
        };
        if !unused {
            continue;
        }
        let mut end = ast.end(imp);
        let b = contents.as_bytes();
        while end < b.len() && b[end] == b' ' {
            end += 1;
        }
        if end == b.len() {
            end = ast.end(imp);
        }
        if end + sep.len() < contents.len() && &contents[end..end + sep.len()] == sep {
            end += sep.len();
        }
        reps.push(Replacement {
            start: ast.start(imp),
            end,
            text: String::new(),
        });
    }
    Ok(reps)
}

fn qualified(ast: &Ast, id: Id) -> String {
    match ast.kind(id) {
        Kind::Ident { name } => name.clone(),
        Kind::Select { expr, name } => format!("{}.{}", qualified(ast, *expr), name),
        _ => String::new(),
    }
}

/// Collects identifier names (outside imports) and declarations that may carry doc comments.
fn collect<'a>(ast: &'a Ast, id: Id, used: &mut HashSet<&'a str>, decls: &mut Vec<Id>, anon: bool) {
    match ast.kind(id) {
        Kind::Import { .. } => return,
        Kind::Ident { name } => {
            used.insert(name);
        }
        Kind::Class(c) => {
            if !anon && !c.implicit {
                decls.push(id);
            }
        }
        Kind::Method(_) | Kind::Package { .. } | Kind::Module { .. } => decls.push(id),
        _ => {}
    }
    match ast.kind(id) {
        Kind::Class(c) => {
            // Fields and enum constants carry doc comments; locals don't.
            for &m in &c.members {
                if ast.is_variable(m) {
                    decls.push(m);
                }
            }
            for ch in ast.children(id) {
                collect(ast, ch, used, decls, false);
            }
        }
        Kind::NewClass { body, .. } => {
            for ch in ast.children(id) {
                collect(ast, ch, used, decls, Some(ch) == *body);
            }
        }
        _ => {
            for ch in ast.children(id) {
                collect(ast, ch, used, decls, false);
            }
        }
    }
}

/// The last doc comment between the previous token and the token at `pos` (javac docComment()).
fn doc_comment_before(toks: &[Tok], pos: usize) -> Option<usize> {
    if pos == NOPOS {
        return None;
    }
    let mut i = toks.partition_point(|t| t.position < pos);
    while i > 0 {
        i -= 1;
        let t = &toks[i];
        if t.is_token {
            return None;
        }
        if t.text.starts_with("/**") || t.text.starts_with("///") {
            return Some(i);
        }
    }
    None
}

/// Records the identifiers in javadoc references (`@link`, `@see`, `@throws`, ...).
fn javadoc_references(comment: &str, out: &mut HashSet<String>) {
    let body: String = if let Some(b) = comment.strip_prefix("/**") {
        let b = b.strip_suffix("*/").unwrap_or(b);
        b.lines()
            .map(|l| {
                let t = l.trim_start();
                t.strip_prefix('*').unwrap_or(t)
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        comment
            .lines()
            .map(|l| {
                let t = l.trim_start();
                t.strip_prefix("///").unwrap_or(t)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    if !comment.starts_with("/**") {
        markdown_reference_links(&body, out);
    }
    let b = body.as_bytes();
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if c == b' ' || c == b'\t' {
            i += 1;
            continue;
        }
        if c == b'{' && body[i..].starts_with("{@") {
            let name_end = body[i + 2..]
                .find(|ch: char| !ch.is_ascii_alphanumeric())
                .map(|k| i + 2 + k)
                .unwrap_or(b.len());
            let tag = &body[i + 2..name_end];
            if matches!(tag, "code" | "literal") {
                // Skip the tag's content (balanced braces).
                let mut depth = 0;
                let mut j = i;
                while j < b.len() {
                    match b[j] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                i = j + 1;
                line_start = false;
                continue;
            }
            if matches!(tag, "link" | "linkplain" | "value") {
                let rest = &body[name_end..];
                let rest_trim = rest.trim_start();
                let r = read_reference(rest_trim);
                reference_idents(r, out);
            }
            i = name_end;
            line_start = false;
            continue;
        }
        if line_start && c == b'@' {
            let name_end = body[i + 1..]
                .find(|ch: char| !ch.is_ascii_alphanumeric())
                .map(|k| i + 1 + k)
                .unwrap_or(b.len());
            let tag = &body[i + 1..name_end];
            let rest = body[name_end..].trim_start();
            match tag {
                "see" | "throws" | "exception" | "uses" | "provides" => {
                    if !rest.starts_with('"') && !rest.starts_with('<') {
                        reference_idents(read_reference(rest), out);
                    }
                }
                "serialField" => {
                    // name type description
                    let after_name = rest
                        .trim_start_matches(|c: char| !c.is_whitespace())
                        .trim_start();
                    reference_idents(read_reference(after_name), out);
                }
                _ => {}
            }
            i = name_end;
            line_start = false;
            continue;
        }
        line_start = false;
        i += 1;
    }
}

/// Markdown reference links `[ref]` and `[text][ref]` (outside code spans) in `///` comments.
fn markdown_reference_links(body: &str, out: &mut HashSet<String>) {
    let b = body.as_bytes();
    let mut i = 0;
    let mut in_code = false;
    while i < b.len() {
        match b[i] {
            b'`' => in_code = !in_code,
            b'\\' => i += 1,
            b'[' if !in_code => {
                if let Some(close) = body[i + 1..].find(']') {
                    let first = &body[i + 1..i + 1 + close];
                    let after = i + 1 + close + 1;
                    let rest = &body[after..];
                    let target = if let Some(r) = rest.strip_prefix('[') {
                        r.find(']').map(|k| &r[..k])
                    } else if rest.starts_with('(') {
                        None
                    } else {
                        Some(first)
                    };
                    if let Some(t) = target {
                        let t = if t.is_empty() { first } else { t };
                        if !t.contains(char::is_whitespace) || t.contains('(') {
                            reference_idents(t, out);
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Reads a javadoc reference signature (javac DocCommentParser.reference).
fn read_reference(s: &str) -> &str {
    let mut depth = 0;
    let mut end = 0;
    for (i, c) in s.char_indices() {
        if depth == 0 && (c.is_whitespace() || c == '}') {
            break;
        }
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 && c == '\n' {
            break;
        }
        end = i + c.len_utf8();
    }
    &s[..end]
}

fn reference_idents(r: &str, out: &mut HashSet<String>) {
    if r.is_empty() {
        return;
    }
    let (qual, member) = match r.find('#') {
        Some(i) => (&r[..i], Some(&r[i + 1..])),
        None => (r, None),
    };
    if !valid_type(qual) || member.is_some_and(|m| !valid_member(m)) {
        return;
    }
    if !qual.is_empty() {
        type_idents(qual, out);
    }
    if let Some(m) = member {
        if let (Some(open), Some(close)) = (m.find('('), m.rfind(')')) {
            for p in m[open + 1..close].split(',') {
                let p = p.trim();
                // a parameter may be followed by a name
                let p = p.split_whitespace().next().unwrap_or("");
                type_idents(p, out);
            }
        }
    }
}

fn valid_type(q: &str) -> bool {
    q.chars()
        .all(|c| text::is_java_identifier_part(c) || ".<>,[]? ".contains(c))
}

fn valid_member(m: &str) -> bool {
    if m.starts_with('#') {
        // `Foo##anchor` (a URL fragment)
        return true;
    }
    let name_end = m.find('(').unwrap_or(m.len());
    let name = &m[..name_end];
    (name.is_empty() || name.chars().all(text::is_java_identifier_part))
        && (name_end == m.len() || m.ends_with(')'))
}

/// Identifiers a TreeScanner would visit in a type: the first segment of each qualified name.
fn type_idents(t: &str, out: &mut HashSet<String>) {
    let mut prev_dot = false;
    let mut cur = String::new();
    for c in t.chars().chain(std::iter::once(' ')) {
        if text::is_java_identifier_part(c) {
            cur.push(c);
            continue;
        }
        if !cur.is_empty() {
            if !prev_dot {
                out.insert(std::mem::take(&mut cur));
            }
            cur.clear();
            prev_dot = false;
        }
        if c == '.' {
            prev_dot = true;
        } else if !c.is_whitespace() {
            prev_dot = false;
        }
    }
}
