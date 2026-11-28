//! A Java lexer producing the raw token stream that google-java-format gets from javac's scanner
//! (JavacTokens): tokens, comments and the whitespace between them.

use crate::FormatError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKind {
    Whitespace,
    Comment,
    Ident,
    Number,
    CharLit,
    StringLit,
    /// An operator or separator; may be several characters (split later).
    Op,
}

#[derive(Clone, Copy, Debug)]
pub struct RawTok {
    pub kind: RawKind,
    pub start: usize,
    pub end: usize,
}

const JAVA_OPERATORS: &[&str] = &[
    ">>>=", "<<=", ">>=", ">>>", "->", "::", "==", "<=", ">=", "!=", "&&", "||", "++", "--", "<<",
    ">>", "+=", "-=", "*=", "/=", "&=", "|=", "^=", "%=",
];

struct Lexer<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    out: Vec<RawTok>,
}

pub fn lex(s: &str) -> Result<Vec<RawTok>, FormatError> {
    let mut lx = Lexer {
        s,
        b: s.as_bytes(),
        i: 0,
        out: Vec::new(),
    };
    lx.run()?;
    Ok(lx.out)
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\x0c' | b'\n' | b'\r')
}

impl Lexer<'_> {
    fn peek(&self, k: usize) -> u8 {
        *self.b.get(self.i + k).unwrap_or(&0)
    }

    fn push(&mut self, kind: RawKind, start: usize) {
        self.out.push(RawTok {
            kind,
            start,
            end: self.i,
        });
    }

    fn err(&self, pos: usize, msg: &str) -> FormatError {
        FormatError::at(self.s, pos, msg)
    }

    fn cur_char(&self) -> char {
        self.s[self.i..].chars().next().unwrap()
    }

    fn run(&mut self) -> Result<(), FormatError> {
        while self.i < self.b.len() {
            let start = self.i;
            let c = self.b[self.i];
            if is_ws(c) {
                while self.i < self.b.len() && is_ws(self.b[self.i]) {
                    self.i += 1;
                }
                self.push(RawKind::Whitespace, start);
                continue;
            }
            if c == b'/' && self.peek(1) == b'/' {
                if self.peek(2) == b'/' {
                    // Markdown doc comment: consecutive `///` lines form one comment (JDK 23+).
                    let mut end;
                    loop {
                        self.skip_to_eol();
                        end = self.i;
                        if self.s[self.i..].starts_with("\r\n") {
                            self.i += 2;
                        } else if self.i < self.b.len() {
                            self.i += 1;
                        }
                        while matches!(self.peek(0), b' ' | b'\t' | b'\x0c') {
                            self.i += 1;
                        }
                        if !self.s[self.i..].starts_with("///") {
                            break;
                        }
                    }
                    self.i = end;
                } else {
                    self.skip_to_eol();
                }
                self.push(RawKind::Comment, start);
                continue;
            }
            if c == b'/' && self.peek(1) == b'*' {
                self.i += 2;
                if self.peek(0) == b'*' && self.peek(1) == b'/' {
                    // `/**/`
                    self.i += 2;
                } else {
                    match self.s[self.i..].find("*/") {
                        Some(k) => self.i += k + 2,
                        None => return Err(self.err(start, "unclosed comment")),
                    }
                }
                self.push(RawKind::Comment, start);
                continue;
            }
            if c == b'"' {
                if self.s[self.i..].starts_with("\"\"\"") {
                    self.text_block(start)?;
                } else {
                    self.i += 1;
                    loop {
                        if self.i >= self.b.len() {
                            return Err(self.err(start, "unclosed string literal"));
                        }
                        match self.b[self.i] {
                            b'"' => {
                                self.i += 1;
                                break;
                            }
                            b'\\' => self.i += 2,
                            b'\n' | b'\r' => {
                                return Err(self.err(start, "unclosed string literal"));
                            }
                            _ => self.i += 1,
                        }
                    }
                }
                self.push(RawKind::StringLit, start);
                continue;
            }
            if c == b'\'' {
                self.i += 1;
                if self.peek(0) == b'\'' {
                    return Err(self.err(start, "empty character literal"));
                }
                loop {
                    match self.peek(0) {
                        b'\'' => {
                            self.i += 1;
                            break;
                        }
                        b'\\' => self.i += 2,
                        b'\n' | b'\r' => {
                            return Err(self.err(start, "illegal line end in character literal"));
                        }
                        _ if self.i >= self.b.len() => {
                            return Err(self.err(start, "unclosed character literal"));
                        }
                        _ => self.i += 1,
                    }
                }
                self.push(RawKind::CharLit, start);
                continue;
            }
            if c.is_ascii_digit() || (c == b'.' && self.peek(1).is_ascii_digit()) {
                self.number();
                self.push(RawKind::Number, start);
                continue;
            }
            if c == b'\\' && self.peek(1) == b'u' {
                return Err(self.err(start, "unicode escapes outside literals are not supported"));
            }
            let ch = self.cur_char();
            if crate::text::is_java_identifier_start(ch) {
                while self.i < self.b.len() {
                    let ch = self.cur_char();
                    if crate::text::is_java_identifier_part(ch) {
                        self.i += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                self.push(RawKind::Ident, start);
                continue;
            }
            if b"(){}[];,.@=><!~?:&|+-*/^%".contains(&c) {
                // Group operator characters like javac's scanner does (greedy over valid
                // operators): gjf's column bookkeeping for split operators depends on it.
                self.i += if c == b'.' && self.b[self.i..].starts_with(b"...") {
                    3
                } else if b"(){}[];,.@".contains(&c) {
                    1
                } else {
                    JAVA_OPERATORS
                        .iter()
                        .filter(|op| self.b[self.i..].starts_with(op.as_bytes()))
                        .map(|op| op.len())
                        .max()
                        .unwrap_or(1)
                };
                self.push(RawKind::Op, start);
                continue;
            }
            return Err(self.err(
                start,
                &format!("illegal character: '{}'", unicode_escape(ch)),
            ));
        }
        Ok(())
    }

    fn skip_to_eol(&mut self) {
        while self.i < self.b.len() && self.b[self.i] != b'\n' && self.b[self.i] != b'\r' {
            self.i += 1;
        }
    }

    fn text_block(&mut self, start: usize) -> Result<(), FormatError> {
        self.i += 3;
        while matches!(self.peek(0), b' ' | b'\t' | b'\x0c') {
            self.i += 1;
        }
        if !matches!(self.peek(0), b'\n' | b'\r') {
            return Err(self.err(
                start,
                "illegal text block open delimiter sequence, missing line terminator",
            ));
        }
        loop {
            if self.i >= self.b.len() {
                return Err(self.err(start, "unclosed text block"));
            }
            match self.b[self.i] {
                b'\\' => self.i += 2,
                b'"' if self.b[self.i..].starts_with(b"\"\"\"") => {
                    self.i += 3;
                    return Ok(());
                }
                _ => self.i += 1,
            }
        }
    }

    fn digits(&mut self, pred: fn(u8) -> bool) {
        while self.i < self.b.len() && (pred(self.b[self.i]) || self.b[self.i] == b'_') {
            self.i += 1;
        }
    }

    fn number(&mut self) {
        let c = self.peek(0);
        if c == b'0' && matches!(self.peek(1), b'x' | b'X') {
            self.i += 2;
            self.digits(|c| c.is_ascii_hexdigit());
            if self.peek(0) == b'.' {
                self.i += 1;
                self.digits(|c| c.is_ascii_hexdigit());
            }
            if matches!(self.peek(0), b'p' | b'P') {
                self.i += 1;
                if matches!(self.peek(0), b'+' | b'-') {
                    self.i += 1;
                }
                self.digits(|c| c.is_ascii_digit());
            }
        } else if c == b'0' && matches!(self.peek(1), b'b' | b'B') {
            self.i += 2;
            self.digits(|c| c == b'0' || c == b'1');
        } else {
            self.digits(|c| c.is_ascii_digit());
            if self.peek(0) == b'.' && !(self.peek(1) == b'.') {
                self.i += 1;
                self.digits(|c| c.is_ascii_digit());
            }
            if matches!(self.peek(0), b'e' | b'E') {
                self.i += 1;
                if matches!(self.peek(0), b'+' | b'-') {
                    self.i += 1;
                }
                self.digits(|c| c.is_ascii_digit());
            }
        }
        if matches!(self.peek(0), b'l' | b'L' | b'f' | b'F' | b'd' | b'D') {
            self.i += 1;
        }
    }
}

fn unicode_escape(c: char) -> String {
    if c.is_ascii_graphic() {
        c.to_string()
    } else {
        format!("\\u{:04x}", c as u32)
    }
}
