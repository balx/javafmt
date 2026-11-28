//! javafmt: a Rust port of google-java-format.
//!
//! Copyright 2015 Google Inc. and the javafmt authors. Licensed under the Apache License, Version
//! 2.0. This is a port of google-java-format (<https://github.com/google/google-java-format>);
//! see NOTICE.

pub mod ast;
pub mod builder;
pub mod cleanup;
pub mod comments;
pub mod doc;
pub mod imports;
pub mod input;
pub mod javadoc;
pub mod lexer;
pub mod output;
pub mod parser;
pub mod strings;
pub mod text;
pub mod visitor;

use std::collections::HashSet;
use std::fmt;

/// An error that prevented formatting (FormatterDiagnostic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatError {
    /// 1-based line, or -1.
    pub line: i64,
    /// 1-based column, or -1.
    pub column: i64,
    pub message: String,
}

impl FormatError {
    pub fn new(message: impl Into<String>) -> Self {
        FormatError {
            line: -1,
            column: -1,
            message: message.into(),
        }
    }

    /// An error at byte offset `pos` in `src`.
    pub fn at(src: &str, pos: usize, message: &str) -> Self {
        let pos = pos.min(src.len());
        let line_start = src[..pos].rfind(['\n', '\r']).map(|i| i + 1).unwrap_or(0);
        let line = text::line_offsets(&src[..pos]).len() as i64;
        let mut col = 0i64;
        for c in src[line_start..pos].chars() {
            if c == '\t' {
                col = col / 8 * 8 + 8;
            } else {
                col += c.len_utf16() as i64;
            }
        }
        FormatError {
            line,
            column: col + 1,
            message: message.to_string(),
        }
    }

    /// Formats like FormatterException.formatDiagnostics.
    pub fn format_diagnostic(&self, path: &str, input: &str) -> String {
        let mut sb = format!("{path}:{self}\n");
        let lines: Vec<&str> = input
            .split("\r\n")
            .flat_map(|l| l.split(['\n', '\r']))
            .collect();
        if self.line > 0 && self.column > 0 && self.line as usize <= lines.len() {
            sb.push_str(
                lines[self.line as usize - 1].trim_end_matches(|c: char| c.is_whitespace()),
            );
            sb.push('\n');
            sb.push_str(&" ".repeat(self.column as usize - 1));
            sb.push_str("^\n");
        }
        sb
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line >= 0 {
            write!(f, "{}:", self.line)?;
        }
        if self.column >= 0 {
            write!(f, "{}:", self.column)?;
        }
        if self.line >= 0 || self.column >= 0 {
            write!(f, " ")?;
        }
        write!(f, "error: {}", self.message)
    }
}

impl std::error::Error for FormatError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Google,
    Aosp,
}

/// Formatter options (JavaFormatterOptions plus the CLI's pass toggles).
#[derive(Clone, Debug)]
pub struct Options {
    pub style: Style,
    pub max_line_length: usize,
    pub format_javadoc: bool,
    pub reorder_modifiers: bool,
    pub cleanup: bool,
    pub sort_imports: bool,
    pub remove_unused_imports: bool,
    pub reflow_long_strings: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            style: Style::Google,
            max_line_length: 100,
            format_javadoc: true,
            reorder_modifiers: true,
            cleanup: true,
            sort_imports: true,
            remove_unused_imports: true,
            reflow_long_strings: true,
        }
    }
}

impl Options {
    pub fn indent_multiplier(&self) -> i32 {
        match self.style {
            Style::Google => 1,
            Style::Aosp => 2,
        }
    }
}

/// A half-open character (byte) range.
pub type CharRange = (usize, usize);

/// Formats a whole Java compilation unit with all passes enabled by `options`, like the gjf CLI.
pub fn format(source: &str, options: &Options) -> Result<String, FormatError> {
    format_ranges(source, &[(0, source.len())], options)
}

/// Formats the given character ranges (Formatter.formatSource with ranges).
pub fn format_ranges(
    source: &str,
    ranges: &[CharRange],
    options: &Options,
) -> Result<String, FormatError> {
    catch(|| {
        let cleaned = cleanup::apply(source, ranges, options)?;
        let (formatted, edit) =
            format_replacements_applied(&cleaned.contents, &cleaned.ranges, options)?;
        if options.reflow_long_strings {
            let mapped = edit.map_ranges(&cleaned.ranges);
            return strings::wrap(options.max_line_length, &formatted, options, &mapped);
        }
        Ok(formatted)
    })
}

/// Only fixes imports (--fix-imports-only).
pub fn fix_imports(source: &str, options: &Options) -> Result<String, FormatError> {
    catch(|| {
        let opts = Options {
            cleanup: false,
            reorder_modifiers: false,
            ..options.clone()
        };
        Ok(cleanup::apply(source, &[(0, source.len())], &opts)?.contents)
    })
}

fn catch<T>(f: impl FnOnce() -> Result<T, FormatError>) -> Result<T, FormatError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "internal error".into());
            Err(FormatError::new(format!("internal formatter error: {msg}")))
        }
    }
}

pub(crate) fn format_replacements_applied(
    source: &str,
    ranges: &[CharRange],
    options: &Options,
) -> Result<(String, cleanup::Edit), FormatError> {
    let reps = format_replacements(source, ranges, options, options.cleanup)?;
    let edit = cleanup::Edit::apply(source, &reps);
    Ok((edit.contents.clone(), edit))
}

/// Formatter.getFormatReplacements: core whitespace formatting of the given ranges.
pub fn format_replacements(
    source: &str,
    ranges: &[CharRange],
    options: &Options,
    reindent: bool,
) -> Result<Vec<output::Replacement>, FormatError> {
    let input = input::Input::new(source)?;
    let ast = parser::parse(source, &input.toks)?;
    let builder = builder::LayoutBuilder::new(&input);
    let mut v = visitor::Visitor::new(&ast, builder, source, options.indent_multiplier());
    v.scan(ast.root);
    v.b.sync(source.len());
    v.b.drain();
    if let Some(e) = v.b.error.take() {
        return Err(e);
    }
    let doc = v.b.build();
    if let Some(e) = v.b.error.take() {
        return Err(e);
    }
    let markdown: HashSet<usize> = std::mem::take(&mut v.markdown_javadoc_positions);
    let line_separator = text::guess_line_separator(source);
    let helper = comments::CommentsHelper {
        input: &input,
        line_separator,
        options,
        markdown_javadoc_positions: markdown,
    };
    let mut tags = std::mem::take(&mut v.b.tags);
    let actions = doc::solve(&doc, options.max_line_length as i32, &helper, &mut tags);
    let blank_lines = std::mem::take(&mut v.b.blank_lines);
    let partial = std::mem::take(&mut v.b.partial_format_ranges);
    let mut out = output::Output::new(line_separator, &input, blank_lines, partial);
    out.replay(actions, &tags);
    out.flush();
    let token_ranges = character_ranges_to_token_ranges(&input, ranges)?;
    Ok(out.format_replacements(&token_ranges, reindent))
}

pub(crate) fn character_ranges_to_token_ranges(
    input: &input::Input,
    ranges: &[CharRange],
) -> Result<Vec<(i32, i32)>, FormatError> {
    let text = &input.text;
    let mut out = Vec::new();
    for &(lo, hi) in ranges {
        if hi > text.len() {
            return Err(FormatError::new(format!(
                "error: invalid offset ({}) or length ({}); offset + length ({}) > file length ({})",
                lo,
                hi - lo,
                hi,
                text.len()
            )));
        }
        let (lo2, hi2) = if lo >= hi { (lo, lo + 1) } else { (lo, hi) };
        let enclosed = input.tokens_in(lo2, hi2);
        let touches_eof = text[hi.min(text.len())..].chars().all(text::is_whitespace);
        if enclosed.is_empty() {
            if touches_eof {
                out.push((input.k_n, input.k_n + 1));
            }
            continue;
        }
        let hi_k = if touches_eof {
            input.k_n + 1
        } else {
            input.tok(*enclosed.last().unwrap()).index + 1
        };
        out.push((input.tok(enclosed[0]).index, hi_k));
    }
    Ok(output::merge_half_open(out))
}
