//! javafmt: a Rust port of google-java-format.
//!
//! Copyright 2015 Google Inc. and the javafmt authors. Licensed under the Apache License, Version
//! 2.0. This is a port of google-java-format (<https://github.com/google/google-java-format>);
//! see NOTICE.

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

/// Formatter options (JavaFormatterOptions plus the CLI's pass toggles).
#[derive(Clone, Debug)]
pub struct Options {
    pub max_line_length: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_line_length: 100,
        }
    }
}

/// Formats a whole Java compilation unit, like the gjf CLI.
///
/// For now this returns the input unchanged.
pub fn format(source: &str, _options: &Options) -> Result<String, FormatError> {
    Ok(source.to_string())
}
