//! A hand-written recursive-descent Java parser (Java 25 syntax), producing trees shaped like
//! javac's, with javac's start positions (the first token of each node) and end positions.

use crate::FormatError;
use crate::ast::*;
use crate::input::Tok;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TK {
    Ident,
    Keyword,
    IntLit,
    LongLit,
    FloatLit,
    DoubleLit,
    CharLit,
    StringLit,
    Op,
    Eof,
}

#[derive(Clone, Copy, Debug)]
struct PT {
    kind: TK,
    pos: usize,
    end: usize,
}

const KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "_",
];

const OPERATORS: &[&str] = &[
    ">>>=", "<<=", ">>=", ">>>", "...", "->", "::", "++", "--", "&&", "||", "==", "!=", "<=", ">=",
    "+=", "-=", "*=", "/=", "&=", "|=", "^=", "%=", "<<", ">>",
];

const PRIMITIVES: &[&str] = &[
    "boolean", "byte", "short", "int", "long", "char", "float", "double", "void",
];

const MODIFIER_KEYWORDS: &[&str] = &[
    "public",
    "protected",
    "private",
    "abstract",
    "static",
    "final",
    "transient",
    "volatile",
    "synchronized",
    "native",
    "strictfp",
    "default",
];

fn lex_tokens(src: &str, toks: &[Tok]) -> Vec<PT> {
    let mut out = Vec::new();
    let sig: Vec<&Tok> = toks
        .iter()
        .filter(|t| t.is_token && !t.text.is_empty())
        .collect();
    let mut i = 0;
    while i < sig.len() {
        let t = sig[i];
        let b = t.text.as_bytes()[0];
        let kind =
            if t.text.len() == 1 && !b.is_ascii_alphanumeric() && b != b'_' && b != b'$' && b < 128
            {
                TK::Op
            } else if b == b'"' {
                TK::StringLit
            } else if b == b'\'' {
                TK::CharLit
            } else if b.is_ascii_digit() || b == b'.' {
                number_kind(&t.text)
            } else if KEYWORDS.contains(&t.text.as_str()) {
                TK::Keyword
            } else {
                TK::Ident
            };
        if kind == TK::Op {
            // Maximal munch over contiguous operator characters.
            let mut best = 1;
            for op in OPERATORS {
                let n = op.len();
                if i + n <= sig.len()
                    && (0..n).all(|k| {
                        sig[i + k].text.len() == 1
                            && sig[i + k].text.as_bytes()[0] == op.as_bytes()[k]
                            && sig[i + k].position == t.position + k
                    })
                    && n > best
                {
                    best = n;
                }
            }
            out.push(PT {
                kind,
                pos: t.position,
                end: t.position + best,
            });
            i += best;
        } else {
            out.push(PT {
                kind,
                pos: t.position,
                end: t.position + t.text.len(),
            });
            i += 1;
        }
    }
    out.push(PT {
        kind: TK::Eof,
        pos: src.len(),
        end: src.len(),
    });
    out
}

fn number_kind(s: &str) -> TK {
    let lower = s.to_ascii_lowercase();
    let hex = lower.starts_with("0x");
    if lower.ends_with('l') {
        TK::LongLit
    } else if lower.ends_with('f') && !hex {
        TK::FloatLit
    } else if (lower.ends_with('d') && !hex)
        || (!hex && (lower.contains('.') || lower.contains('e')))
        || (hex && lower.contains('p'))
    {
        if lower.ends_with('f') {
            TK::FloatLit
        } else {
            TK::DoubleLit
        }
    } else {
        TK::IntLit
    }
}

pub fn parse(src: &str, toks: &[Tok]) -> Result<Ast, FormatError> {
    let mut p = Parser {
        src,
        toks: lex_tokens(src, toks),
        i: 0,
        prev_end: 0,
        nodes: Vec::new(),
        no_lambda: false,
    };
    let root = p.compilation_unit()?;
    Ok(Ast {
        nodes: p.nodes,
        root,
        doc_comments: Vec::new(),
    })
}

type R<T> = Result<T, FormatError>;

struct Parser<'a> {
    src: &'a str,
    toks: Vec<PT>,
    i: usize,
    prev_end: usize,
    nodes: Vec<Node>,
    /// javac's NOLAMBDA mode (case labels and guards).
    no_lambda: bool,
}

struct Mark {
    i: usize,
    prev_end: usize,
    nodes: usize,
    toks: Option<Vec<PT>>,
}

impl<'a> Parser<'a> {
    // ---- token helpers ----

    fn tok(&self, k: usize) -> PT {
        self.toks[(self.i + k).min(self.toks.len() - 1)]
    }
    fn text_of(&self, t: PT) -> &'a str {
        &self.src[t.pos..t.end]
    }
    fn text(&self, k: usize) -> &'a str {
        self.text_of(self.tok(k))
    }
    fn kind(&self, k: usize) -> TK {
        self.tok(k).kind
    }
    fn pos(&self) -> usize {
        self.tok(0).pos
    }
    fn is(&self, s: &str) -> bool {
        let t = self.tok(0);
        t.kind != TK::Eof && self.text_of(t) == s && !matches!(t.kind, TK::StringLit | TK::CharLit)
    }
    fn is_at(&self, k: usize, s: &str) -> bool {
        let t = self.tok(k);
        t.kind != TK::Eof && self.text_of(t) == s && !matches!(t.kind, TK::StringLit | TK::CharLit)
    }
    fn is_ident(&self, k: usize) -> bool {
        self.kind(k) == TK::Ident
    }
    /// Identifier, `_`, `assert` or `enum` (javac's LAX_IDENTIFIER).
    fn is_lax_ident(&self, k: usize) -> bool {
        self.is_ident(k)
            || matches!(self.text(k), "_" | "assert" | "enum") && self.kind(k) == TK::Keyword
    }
    fn next(&mut self) -> PT {
        let t = self.tok(0);
        self.prev_end = t.end;
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }
    fn accept(&mut self, s: &str) -> R<PT> {
        if self.is(s) {
            Ok(self.next())
        } else {
            Err(self.expected(&format!("'{s}'")))
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.is(s) {
            self.next();
            true
        } else {
            false
        }
    }
    fn expected(&self, what: &str) -> FormatError {
        let t = self.tok(0);
        if t.kind == TK::Eof {
            FormatError::at(self.src, self.prev_end, "reached end of file while parsing")
        } else {
            FormatError::at(self.src, t.pos, &format!("{what} expected"))
        }
    }
    fn ident(&mut self) -> R<String> {
        if self.is_ident(0) || self.is("_") {
            Ok({
                let t = self.next();
                self.text_of(t)
            }
            .to_string())
        } else {
            Err(self.expected("<identifier>"))
        }
    }
    /// Splits a leading `>` off the current token (for closing type argument lists).
    fn accept_gt(&mut self) -> R<()> {
        let t = self.tok(0);
        let s = self.text_of(t);
        if t.kind == TK::Op && s.starts_with('>') {
            if s.len() == 1 {
                self.next();
            } else {
                self.prev_end = t.pos + 1;
                self.toks[self.i].pos += 1;
            }
            Ok(())
        } else {
            Err(self.expected("'>'"))
        }
    }
    fn mark(&self) -> Mark {
        Mark {
            i: self.i,
            prev_end: self.prev_end,
            nodes: self.nodes.len(),
            toks: None,
        }
    }
    fn mark_full(&self) -> Mark {
        Mark {
            toks: Some(self.toks[self.i..].to_vec()),
            ..self.mark()
        }
    }
    fn reset(&mut self, m: Mark) {
        self.i = m.i;
        self.prev_end = m.prev_end;
        self.nodes.truncate(m.nodes);
        if let Some(t) = m.toks {
            let n = self.toks.len();
            self.toks.splice(m.i..n, t);
        }
    }

    fn mk(&mut self, kind: Kind, start: usize) -> Id {
        self.nodes.push(Node {
            kind,
            start,
            end: self.prev_end,
        });
        self.nodes.len() - 1
    }
    fn start(&self, id: Id) -> usize {
        self.nodes[id].start
    }
    fn set_end(&mut self, id: Id, end: usize) {
        self.nodes[id].end = end;
    }
    fn empty_mods(&mut self) -> Id {
        self.nodes.push(Node {
            kind: Kind::Modifiers {
                flags: 0,
                annotations: Vec::new(),
            },
            start: NOPOS,
            end: NOPOS,
        });
        self.nodes.len() - 1
    }

    // ---- compilation unit ----

    fn compilation_unit(&mut self) -> R<Id> {
        let mut pkg = None;
        let mut imports = Vec::new();
        let mut decls = Vec::new();
        let mut module = None;
        // Package annotations / package declaration.
        let m = self.mark();
        let start = self.pos();
        let mut annos = Vec::new();
        while self.is("@") && !self.is_at(1, "interface") {
            annos.push(self.annotation()?);
        }
        if self.is("package") {
            self.next();
            let name = self.qualident()?;
            self.accept(";")?;
            pkg = Some(self.mk(
                Kind::Package {
                    annotations: annos,
                    name,
                },
                start,
            ));
        } else {
            self.reset(m);
        }
        let mut first_type_decl = true;
        while self.kind(0) != TK::Eof {
            // javac slurps semicolons before the first type declaration; they become `Skip`
            // declarations, or an error if an import follows.
            let mut semis = Vec::new();
            if first_type_decl {
                while self.is(";") {
                    let s = self.pos();
                    self.next();
                    semis.push(self.mk(Kind::Empty, s));
                }
                if self.kind(0) == TK::Eof {
                    break;
                }
            }
            if first_type_decl && self.is("import") {
                if let Some(&s) = semis.first() {
                    let p = self.start(s);
                    return Err(FormatError::at(self.src, p, "extraneous semicolon"));
                }
                imports.push(self.import_decl()?);
                continue;
            }
            // Module declaration?
            let m = self.mark();
            let start = self.pos();
            let mut annos = Vec::new();
            while self.is("@") && !self.is_at(1, "interface") {
                annos.push(self.annotation()?);
            }
            if (self.is("module") || (self.is("open") && self.is_at(1, "module")))
                && (self.is_ident(1) || self.is_at(1, "module"))
            {
                module = Some(self.module_decl(annos, start)?);
                break;
            }
            self.reset(m);
            decls.extend(semis);
            if self.is(";") {
                let s = self.pos();
                self.next();
                decls.push(self.mk(Kind::Empty, s));
                first_type_decl = false;
                continue;
            }
            if self.is("import") {
                return Err(self.expected("class, interface, enum, or record"));
            }
            let mods = self.modifiers_opt()?;
            if self.is_type_decl_start() {
                decls.push(self.type_decl(mods)?);
            } else {
                // Compact source file: top-level methods and fields.
                decls.retain(|&d| !matches!(self.nodes[d].kind, Kind::Empty));
                return self.implicit_class(pkg, imports, decls, mods);
            }
            first_type_decl = false;
        }
        if self.kind(0) != TK::Eof {
            return Err(self.expected("<EOF>"));
        }
        Ok(self.mk(
            Kind::CompilationUnit {
                pkg,
                imports,
                decls,
                module,
            },
            0,
        ))
    }

    fn implicit_class(
        &mut self,
        pkg: Option<Id>,
        imports: Vec<Id>,
        mut decls: Vec<Id>,
        first_mods: Id,
    ) -> R<Id> {
        let start = self.pos();
        let mut members = Vec::new();
        let mut mods = Some(first_mods);
        loop {
            let m = match mods.take() {
                Some(m) => m,
                None => {
                    if self.kind(0) == TK::Eof {
                        break;
                    }
                    if self.eat(";") {
                        continue;
                    }
                    self.modifiers_opt()?
                }
            };
            if self.is_type_decl_start() {
                members.push(self.type_decl(m)?);
            } else {
                members.extend(self.member_rest(m, "", false, false)?);
            }
        }
        let mods = self.empty_mods();
        let cls = self.mk(
            Kind::Class(Box::new(ClassDecl {
                kind: ClassKind::Class,
                mods,
                name: String::new(),
                tparams: Vec::new(),
                extends: None,
                implements: Vec::new(),
                permits: Vec::new(),
                components: Vec::new(),
                members,
                implicit: true,
            })),
            start,
        );
        decls.push(cls);
        Ok(self.mk(
            Kind::CompilationUnit {
                pkg,
                imports,
                decls,
                module: None,
            },
            0,
        ))
    }

    fn import_decl(&mut self) -> R<Id> {
        let start = self.pos();
        self.accept("import")?;
        let mut is_static = false;
        let mut is_module = false;
        if self.is("static") {
            self.next();
            is_static = true;
        } else if self.is("module") && self.is_ident(1) {
            self.next();
            is_module = true;
        }
        let s = self.pos();
        let mut name = {
            let n = self.ident()?;
            self.mk(Kind::Ident { name: n }, s)
        };
        while self.eat(".") {
            let n = if self.is("*") {
                self.next();
                "*".to_string()
            } else {
                self.ident()?
            };
            name = self.mk(
                Kind::Select {
                    expr: name,
                    name: n,
                },
                s,
            );
        }
        self.accept(";")?;
        Ok(self.mk(
            Kind::Import {
                is_static,
                is_module,
                name,
            },
            start,
        ))
    }

    fn qualident(&mut self) -> R<Id> {
        let s = self.pos();
        let n = self.ident()?;
        let mut e = self.mk(Kind::Ident { name: n }, s);
        while self.is(".") && (self.is_ident(1) || self.is_at(1, "_")) {
            self.next();
            let n = self.ident()?;
            e = self.mk(Kind::Select { expr: e, name: n }, s);
        }
        Ok(e)
    }

    fn module_decl(&mut self, annos: Vec<Id>, start: usize) -> R<Id> {
        let open = self.eat("open");
        self.accept("module")?;
        let name = self.qualident()?;
        self.accept("{")?;
        let mut directives = Vec::new();
        while !self.is("}") {
            let s = self.pos();
            let d = match self.text(0) {
                "requires" => {
                    self.next();
                    loop {
                        if (self.is("transitive") && !(self.is_at(1, ";") || self.is_at(1, ".")))
                            || self.is("static")
                        {
                            self.next();
                        } else {
                            break;
                        }
                    }
                    let name = self.qualident()?;
                    self.accept(";")?;
                    Kind::Requires { name }
                }
                "exports" | "opens" => {
                    let exports = self.next();
                    let exports = self.text_of(exports) == "exports";
                    let pkg = self.qualident()?;
                    let mut modules = None;
                    if self.eat("to") {
                        let mut ms = vec![self.qualident()?];
                        while self.eat(",") {
                            ms.push(self.qualident()?);
                        }
                        modules = Some(ms);
                    }
                    self.accept(";")?;
                    if exports {
                        Kind::Exports { pkg, modules }
                    } else {
                        Kind::Opens { pkg, modules }
                    }
                }
                "provides" => {
                    self.next();
                    let service = self.qualident()?;
                    self.accept("with")?;
                    let mut impls = vec![self.qualident()?];
                    while self.eat(",") {
                        impls.push(self.qualident()?);
                    }
                    self.accept(";")?;
                    Kind::Provides { service, impls }
                }
                "uses" => {
                    self.next();
                    let name = self.qualident()?;
                    self.accept(";")?;
                    Kind::Uses { name }
                }
                _ => return Err(self.expected("'}'")),
            };
            directives.push(self.mk(d, s));
        }
        self.accept("}")?;
        Ok(self.mk(
            Kind::Module {
                annos,
                open,
                name,
                directives,
            },
            start,
        ))
    }

    // ---- modifiers & annotations ----

    fn is_sealed_start(&self, k: usize) -> bool {
        self.is_at(k, "sealed") && self.kind(k) == TK::Ident && self.is_class_start_after(k + 1)
    }
    fn is_non_sealed_start(&self, k: usize) -> bool {
        self.is_at(k, "non")
            && self.is_at(k + 1, "-")
            && self.is_at(k + 2, "sealed")
            && self.tok(k + 1).pos == self.tok(k).end
            && self.tok(k + 2).pos == self.tok(k + 1).end
            && self.is_class_start_after(k + 3)
    }
    fn is_class_start_after(&self, k: usize) -> bool {
        let t = self.text(k);
        matches!(t, "class" | "interface" | "enum" | "@")
            || MODIFIER_KEYWORDS.contains(&t)
            || (t == "record" && self.is_ident(k + 1))
            || self.is_sealed_start(k)
            || (t == "non" && self.is_at(k + 1, "-"))
    }

    fn modifiers_opt(&mut self) -> R<Id> {
        let start = self.pos();
        let mut flags = 0u32;
        let mut annotations = Vec::new();
        let mut any = false;
        loop {
            let t = self.text(0);
            let f = if self.kind(0) == TK::Keyword {
                flags::from_keyword(t)
            } else {
                0
            };
            if f != 0 {
                // `default` is only a modifier when not followed by `:` or `->`.
                if t == "default" && (self.is_at(1, ":") || self.is_at(1, "->")) {
                    break;
                }
                flags |= f;
                self.next();
                any = true;
            } else if self.is("@") && !self.is_at(1, "interface") {
                annotations.push(self.annotation()?);
                any = true;
            } else if self.is_non_sealed_start(0) {
                self.next();
                self.next();
                self.next();
                flags |= flags::NON_SEALED;
                any = true;
            } else if self.is_sealed_start(0) {
                self.next();
                flags |= flags::SEALED;
                any = true;
            } else {
                break;
            }
        }
        let (start, end) = if any {
            (start, self.prev_end)
        } else {
            (NOPOS, NOPOS)
        };
        self.nodes.push(Node {
            kind: Kind::Modifiers { flags, annotations },
            start,
            end,
        });
        Ok(self.nodes.len() - 1)
    }

    fn annotation(&mut self) -> R<Id> {
        let start = self.pos();
        self.accept("@")?;
        let ty = self.qualident()?;
        let mut args = Vec::new();
        if self.is("(") {
            self.next();
            if !self.is(")") {
                loop {
                    args.push(self.annotation_arg()?);
                    if !self.eat(",") {
                        break;
                    }
                }
            }
            self.accept(")")?;
        }
        Ok(self.mk(Kind::Annotation { ty, args }, start))
    }

    fn annotation_arg(&mut self) -> R<Id> {
        if (self.is_ident(0) || self.is("_")) && self.is_at(1, "=") && !self.is_at(2, "=") {
            let s = self.pos();
            let n = self.ident()?;
            let lhs = self.mk(Kind::Ident { name: n }, s);
            self.accept("=")?;
            let rhs = self.annotation_value()?;
            Ok(self.mk(Kind::Assign { lhs, rhs }, s))
        } else {
            self.annotation_value()
        }
    }

    fn annotation_value(&mut self) -> R<Id> {
        if self.is("@") {
            self.annotation()
        } else if self.is("{") {
            let s = self.pos();
            self.next();
            let mut inits = Vec::new();
            while !self.is("}") {
                if self.eat(",") {
                    continue;
                }
                inits.push(self.annotation_value()?);
                if !self.is("}") {
                    self.accept(",")?;
                }
            }
            self.accept("}")?;
            Ok(self.mk(
                Kind::NewArray {
                    elem: None,
                    dims: Vec::new(),
                    inits: Some(inits),
                    dim_annos: Vec::new(),
                },
                s,
            ))
        } else {
            self.expr_no_lambda_assign()
        }
    }

    fn type_annotations_opt(&mut self) -> R<Vec<Id>> {
        let mut v = Vec::new();
        while self.is("@") && !self.is_at(1, "interface") {
            v.push(self.annotation()?);
        }
        Ok(v)
    }

    // ---- type declarations ----

    fn is_type_decl_start(&self) -> bool {
        self.is("class")
            || self.is("interface")
            || self.is("enum")
            || (self.is("@") && self.is_at(1, "interface"))
            || self.is_record_start()
    }

    fn is_record_start(&self) -> bool {
        self.is("record") && self.kind(0) == TK::Ident && self.is_ident(1)
    }

    fn type_decl(&mut self, mods: Id) -> R<Id> {
        let start = if self.start(mods) != NOPOS {
            self.start(mods)
        } else {
            self.pos()
        };
        let kind = if self.eat("class") {
            ClassKind::Class
        } else if self.eat("interface") {
            ClassKind::Interface
        } else if self.eat("enum") {
            ClassKind::Enum
        } else if self.is("@") {
            self.next();
            self.accept("interface")?;
            ClassKind::Annotation
        } else if self.is("record") {
            self.next();
            ClassKind::Record
        } else {
            return Err(self.expected("class, interface, enum, or record"));
        };
        let name = self.ident()?;
        let tparams = self.type_params_opt()?;
        let mut components = Vec::new();
        if kind == ClassKind::Record {
            components = self.formal_params(true)?.1;
        }
        let mut extends = None;
        let mut implements = Vec::new();
        let mut permits = Vec::new();
        if self.eat("extends") {
            if kind == ClassKind::Interface {
                implements = self.type_list()?;
            } else {
                extends = Some(self.parse_type()?);
            }
        }
        if self.eat("implements") {
            implements = self.type_list()?;
        }
        if self.is("permits") && self.kind(0) == TK::Ident {
            self.next();
            permits = self.type_list()?;
        }
        let members = match kind {
            ClassKind::Enum => self.enum_body(&name)?,
            _ => self.class_body(
                &name,
                kind == ClassKind::Interface || kind == ClassKind::Annotation,
                kind == ClassKind::Record,
            )?,
        };
        Ok(self.mk(
            Kind::Class(Box::new(ClassDecl {
                kind,
                mods,
                name,
                tparams,
                extends,
                implements,
                permits,
                components,
                members,
                implicit: false,
            })),
            start,
        ))
    }

    fn type_list(&mut self) -> R<Vec<Id>> {
        let mut v = vec![self.parse_type()?];
        while self.eat(",") {
            v.push(self.parse_type()?);
        }
        Ok(v)
    }

    fn type_params_opt(&mut self) -> R<Vec<Id>> {
        let mut v = Vec::new();
        if self.is("<") {
            self.next();
            loop {
                let s = self.pos();
                let annotations = self.type_annotations_opt()?;
                let name = self.ident()?;
                let mut bounds = Vec::new();
                if self.eat("extends") {
                    bounds.push(self.parse_type()?);
                    while self.eat("&") {
                        bounds.push(self.parse_type()?);
                    }
                }
                v.push(self.mk(
                    Kind::TypeParameter {
                        annotations,
                        name,
                        bounds,
                    },
                    s,
                ));
                if !self.eat(",") {
                    break;
                }
            }
            self.accept_gt()?;
        }
        Ok(v)
    }

    fn class_body(&mut self, class_name: &str, is_interface: bool, is_record: bool) -> R<Vec<Id>> {
        self.accept("{")?;
        let mut members = Vec::new();
        while !self.is("}") {
            if self.kind(0) == TK::Eof {
                return Err(self.expected("'}'"));
            }
            members.extend(self.class_body_decl(class_name, is_interface, is_record)?);
        }
        self.accept("}")?;
        Ok(members)
    }

    fn class_body_decl(
        &mut self,
        class_name: &str,
        is_interface: bool,
        is_record: bool,
    ) -> R<Vec<Id>> {
        if self.eat(";") {
            return Ok(Vec::new());
        }
        let block_start = self.pos();
        let mods = self.modifiers_opt()?;
        if self.is_type_decl_start() {
            return Ok(vec![self.type_decl(mods)?]);
        }
        if self.is("{") {
            let (flags, annos) = {
                let (f, a) = match &self.nodes[mods].kind {
                    Kind::Modifiers { flags, annotations } => (*flags, annotations.len()),
                    _ => unreachable!(),
                };
                (f, a)
            };
            if flags & !flags::STATIC == 0 && annos == 0 {
                let is_static = flags & flags::STATIC != 0;
                let b = self.block_with(block_start, is_static)?;
                return Ok(vec![b]);
            }
        }
        self.member_rest(mods, class_name, is_interface, is_record)
    }

    /// Methods, constructors and fields after the modifiers.
    fn member_rest(
        &mut self,
        mods: Id,
        class_name: &str,
        is_interface: bool,
        is_record: bool,
    ) -> R<Vec<Id>> {
        let _ = class_name;
        let tparams_start = self.pos();
        let tparams = self.type_params_opt()?;
        if !tparams.is_empty() && self.nodes[mods].start == NOPOS {
            self.nodes[mods].start = tparams_start;
            self.nodes[mods].end = tparams_start;
        }
        let annos_after = self.type_annotations_opt()?;
        if !annos_after.is_empty() {
            if let Kind::Modifiers { annotations, .. } = &mut self.nodes[mods].kind {
                annotations.extend(annos_after.iter().copied());
            }
            if self.nodes[mods].start == NOPOS {
                self.nodes[mods].start = self.start(annos_after[0]);
            }
        }
        let decl_start = if self.nodes[mods].start != NOPOS {
            self.nodes[mods].start
        } else {
            self.pos()
        };
        // Constructor: Ident '(' (or Ident '{' in a record).
        if (self.is_ident(0) || self.is("_"))
            && ((self.is_at(1, "(") && !is_interface) || (is_record && self.is_at(1, "{")))
        {
            self.next();
            let compact = self.is("{");
            return Ok(vec![self.method_rest(
                decl_start,
                mods,
                tparams,
                None,
                "<init>".into(),
                compact,
            )?]);
        }
        let is_void = self.is("void");
        let ty = if is_void {
            let s = self.pos();
            self.next();
            self.mk(
                Kind::PrimitiveType {
                    name: "void".into(),
                },
                s,
            )
        } else {
            self.parse_type()?
        };
        let name = self.ident()?;
        if self.is("(") {
            return Ok(vec![self.method_rest(
                decl_start,
                mods,
                tparams,
                Some(ty),
                name,
                false,
            )?]);
        }
        if !tparams.is_empty() || is_void {
            return Err(self.expected("'('"));
        }
        // Field(s).
        let mut defs = Vec::new();
        self.var_declarators_rest(decl_start, mods, ty, name, &mut defs, false)?;
        self.accept(";")?;
        let last = *defs.last().unwrap();
        self.set_end(last, self.prev_end);
        Ok(defs)
    }

    fn method_rest(
        &mut self,
        start: usize,
        mods: Id,
        tparams: Vec<Id>,
        ret: Option<Id>,
        name: String,
        compact: bool,
    ) -> R<Id> {
        let mut params = Vec::new();
        let mut receiver = None;
        if !compact {
            let (r, p) = self.formal_params(false)?;
            receiver = r;
            params = p;
        }
        let mut ret = ret;
        if let Some(r) = ret {
            ret = Some(self.brackets_opt(r)?);
        }
        let mut throws = Vec::new();
        if self.eat("throws") {
            throws.push(self.qualified_type()?);
            while self.eat(",") {
                throws.push(self.qualified_type()?);
            }
        }
        let mut body = None;
        let mut default = None;
        if self.is("{") {
            body = Some(self.block()?);
        } else {
            if self.eat("default") {
                default = Some(self.annotation_value()?);
            }
            self.accept(";")?;
        }
        Ok(self.mk(
            Kind::Method(Box::new(MethodDecl {
                mods,
                tparams,
                ret,
                name,
                params,
                receiver,
                throws,
                body,
                default,
                compact_ctor: compact,
            })),
            start,
        ))
    }

    fn qualified_type(&mut self) -> R<Id> {
        self.parse_type()
    }

    /// Parses `( params )`, returning the receiver parameter (if any) and the parameters.
    fn formal_params(&mut self, record: bool) -> R<(Option<Id>, Vec<Id>)> {
        let _ = record;
        self.accept("(")?;
        let mut params = Vec::new();
        let mut receiver = None;
        if !self.is(")") {
            loop {
                let p = self.formal_param()?;
                if matches!(&self.nodes[p].kind, Kind::Variable(v) if v.name_expr.is_some()) {
                    receiver = Some(p);
                } else {
                    params.push(p);
                }
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.accept(")")?;
        Ok((receiver, params))
    }

    fn formal_param(&mut self) -> R<Id> {
        let mods = self.modifiers_opt()?;
        let start = if self.nodes[mods].start != NOPOS {
            self.nodes[mods].start
        } else {
            self.pos()
        };
        let mut ty = self.parse_type()?;
        // varargs, possibly annotated
        let m = self.mark();
        let annos = self.type_annotations_opt()?;
        if self.is("...") {
            self.next();
            let arr = self.mk(Kind::ArrayType { elem: ty }, self.start(ty));
            ty = if annos.is_empty() {
                arr
            } else {
                self.mk(
                    Kind::AnnotatedType {
                        annos,
                        underlying: arr,
                    },
                    self.start(ty),
                )
            };
        } else {
            self.reset(m);
        }
        // receiver parameter: `Type this` or `Type Outer.this`
        if self.is("this") || ((self.is_ident(0)) && self.is_at(1, ".") && self.is_at(2, "this")) {
            let s = self.pos();
            let name_expr = if self.is("this") {
                self.next();
                self.mk(
                    Kind::Ident {
                        name: "this".into(),
                    },
                    s,
                )
            } else {
                let mut e = {
                    let n = self.ident()?;
                    self.mk(Kind::Ident { name: n }, s)
                };
                while self.eat(".") {
                    let n = if self.eat("this") {
                        "this".to_string()
                    } else {
                        self.ident()?
                    };
                    e = self.mk(
                        Kind::Select {
                            expr: e,
                            name: n.clone(),
                        },
                        s,
                    );
                    if n == "this" {
                        break;
                    }
                }
                e
            };
            return Ok(self.mk(
                Kind::Variable(Box::new(VarDecl {
                    mods,
                    ty: Some(ty),
                    name: "this".into(),
                    name_expr: Some(name_expr),
                    init: None,
                    is_enum_constant: false,
                })),
                start,
            ));
        }
        let name = self.ident()?;
        let ty = self.brackets_opt(ty)?;
        let ty = if self.is_var_type(ty) { None } else { Some(ty) };
        Ok(self.mk(
            Kind::Variable(Box::new(VarDecl {
                mods,
                ty,
                name,
                name_expr: None,
                init: None,
                is_enum_constant: false,
            })),
            start,
        ))
    }

    fn ast_mods_annotations(&self, mods: Id) -> Vec<Id> {
        match &self.nodes[mods].kind {
            Kind::Modifiers { annotations, .. } => annotations.clone(),
            _ => Vec::new(),
        }
    }

    fn is_var_type(&self, ty: Id) -> bool {
        matches!(&self.nodes[ty].kind, Kind::Ident { name } if name == "var")
    }

    fn var_declarators_rest(
        &mut self,
        start: usize,
        mods: Id,
        ty: Id,
        first_name: String,
        out: &mut Vec<Id>,
        local: bool,
    ) -> R<()> {
        let mut name = first_name;
        loop {
            let vty = self.brackets_opt(ty)?;
            let mut init = None;
            if self.eat("=") {
                init = Some(self.variable_initializer()?);
            }
            let vty = if local && self.is_var_type(vty) {
                None
            } else {
                Some(vty)
            };
            out.push(self.mk(
                Kind::Variable(Box::new(VarDecl {
                    mods,
                    ty: vty,
                    name,
                    name_expr: None,
                    init,
                    is_enum_constant: false,
                })),
                start,
            ));
            if !self.eat(",") {
                break;
            }
            name = self.ident()?;
        }
        Ok(())
    }

    fn variable_initializer(&mut self) -> R<Id> {
        if self.is("{") {
            self.array_initializer(None)
        } else {
            self.expression()
        }
    }

    fn array_initializer(&mut self, elem: Option<Id>) -> R<Id> {
        let s = self.pos();
        self.accept("{")?;
        let mut inits = Vec::new();
        if self.eat(",") {
            // `{,}`
        } else {
            while !self.is("}") {
                inits.push(self.variable_initializer()?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.accept("}")?;
        let start = elem.map(|_| s).unwrap_or(s);
        Ok(self.mk(
            Kind::NewArray {
                elem,
                dims: Vec::new(),
                inits: Some(inits),
                dim_annos: Vec::new(),
            },
            start,
        ))
    }

    fn enum_body(&mut self, name: &str) -> R<Vec<Id>> {
        self.accept("{")?;
        let mut members = Vec::new();
        // constants
        loop {
            if self.is(";") || self.is("}") {
                break;
            }
            if self.is(",") {
                self.next();
                continue;
            }
            let m = self.mark();
            let start = self.pos();
            let annos = self.type_annotations_opt()?;
            if (self.is_ident(0) || self.is("_"))
                && (self.is_at(1, ",")
                    || self.is_at(1, ";")
                    || self.is_at(1, "}")
                    || self.is_at(1, "(")
                    || self.is_at(1, "{"))
            {
                let mods = if annos.is_empty() {
                    self.empty_mods()
                } else {
                    let s0 = self.start(annos[0]);
                    let e = self.prev_end;
                    self.nodes.push(Node {
                        kind: Kind::Modifiers {
                            flags: 0,
                            annotations: annos,
                        },
                        start: s0,
                        end: e,
                    });
                    self.nodes.len() - 1
                };
                let ident_start = self.pos();
                let cname = self.ident()?;
                let mut args = Vec::new();
                if self.is("(") {
                    args = self.arguments()?;
                }
                let mut body = None;
                if self.is("{") {
                    let bs = self.pos();
                    let bmods = self.empty_mods();
                    let members = self.class_body("", false, false)?;
                    body = Some(self.mk(
                        Kind::Class(Box::new(ClassDecl {
                            kind: ClassKind::Class,
                            mods: bmods,
                            name: String::new(),
                            tparams: Vec::new(),
                            extends: None,
                            implements: Vec::new(),
                            permits: Vec::new(),
                            components: Vec::new(),
                            members,
                            implicit: false,
                        })),
                        bs,
                    ));
                }
                let clazz = self.mk(
                    Kind::Ident {
                        name: name.to_string(),
                    },
                    ident_start,
                );
                let init = self.mk(
                    Kind::NewClass {
                        encl: None,
                        targs: Vec::new(),
                        clazz,
                        args,
                        body,
                    },
                    ident_start,
                );
                members.push(self.mk(
                    Kind::Variable(Box::new(VarDecl {
                        mods,
                        ty: None,
                        name: cname,
                        name_expr: None,
                        init: Some(init),
                        is_enum_constant: true,
                    })),
                    start,
                ));
                if !self.is(",") {
                    break;
                }
            } else {
                self.reset(m);
                break;
            }
        }
        if self.eat(";") {
            while !self.is("}") {
                if self.kind(0) == TK::Eof {
                    return Err(self.expected("'}'"));
                }
                members.extend(self.class_body_decl(name, false, false)?);
            }
        }
        self.accept("}")?;
        Ok(members)
    }

    // ---- types ----

    /// Parses a type, including leading type annotations.
    fn parse_type(&mut self) -> R<Id> {
        let start = self.pos();
        let annos = self.type_annotations_opt()?;
        let t = self.unannotated_type()?;
        if annos.is_empty() {
            Ok(t)
        } else {
            Ok(self.insert_annotations(annos, t, start))
        }
    }

    /// javac's insertAnnotationsToMostInner: annotations on an array type apply to the element type.
    fn insert_annotations(&mut self, annos: Vec<Id>, t: Id, start: usize) -> Id {
        if let Kind::ArrayType { elem } = self.nodes[t].kind {
            let inner = self.insert_annotations(annos, elem, start);
            self.nodes[t].kind = Kind::ArrayType { elem: inner };
            self.nodes[t].start = start;
            return t;
        }
        if let Kind::AnnotatedType { underlying, .. } = self.nodes[t].kind {
            if matches!(self.nodes[underlying].kind, Kind::ArrayType { .. }) {
                let inner = self.insert_annotations(annos, underlying, start);
                if let Kind::AnnotatedType { underlying: u, .. } = &mut self.nodes[t].kind {
                    *u = inner;
                }
                self.nodes[t].start = start;
                return t;
            }
        }
        let end = self.nodes[t].end;
        self.nodes.push(Node {
            kind: Kind::AnnotatedType {
                annos,
                underlying: t,
            },
            start,
            end,
        });
        self.nodes.len() - 1
    }

    fn unannotated_type(&mut self) -> R<Id> {
        let s = self.pos();
        let t = if PRIMITIVES.contains(&self.text(0)) && self.kind(0) == TK::Keyword {
            let n = self.text(0).to_string();
            self.next();
            self.mk(Kind::PrimitiveType { name: n }, s)
        } else {
            self.class_type()?
        };
        self.brackets_opt(t)
    }

    fn class_type(&mut self) -> R<Id> {
        let s = self.pos();
        let n = self.ident()?;
        let mut t = self.mk(Kind::Ident { name: n }, s);
        loop {
            if self.is("<") {
                let args = self.type_args(true)?;
                t = self.mk(Kind::ParameterizedType { base: t, args }, s);
            }
            if self.is(".")
                && (self.is_ident(1)
                    || self.is_at(1, "_")
                    || (self.is_at(1, "@") && !self.is_at(2, "interface")))
            {
                self.next();
                let annos = self.type_annotations_opt()?;
                let n = self.ident()?;
                t = self.mk(Kind::Select { expr: t, name: n }, s);
                if !annos.is_empty() {
                    t = self.mk(
                        Kind::AnnotatedType {
                            annos,
                            underlying: t,
                        },
                        s,
                    );
                }
            } else {
                break;
            }
        }
        Ok(t)
    }

    /// Parses `< args >`; `diamond` allows `<>`.
    fn type_args(&mut self, diamond: bool) -> R<Vec<Id>> {
        self.accept("<")?;
        let mut args = Vec::new();
        if diamond && self.is(">") {
            self.accept_gt()?;
            return Ok(args);
        }
        loop {
            args.push(self.type_arg()?);
            if !self.eat(",") {
                break;
            }
        }
        self.accept_gt()?;
        Ok(args)
    }

    fn type_arg(&mut self) -> R<Id> {
        let s = self.pos();
        let annos = self.type_annotations_opt()?;
        if self.is("?") {
            self.next();
            let (kind, bound) = if self.eat("extends") {
                (WildKind::Extends, Some(self.parse_type()?))
            } else if self.eat("super") {
                (WildKind::Super, Some(self.parse_type()?))
            } else {
                (WildKind::Unbound, None)
            };
            let w = self.mk(
                Kind::Wildcard { kind, bound },
                if annos.is_empty() {
                    s
                } else {
                    self.pos_after(&annos)
                },
            );
            if annos.is_empty() {
                return Ok(w);
            }
            return Ok(self.mk(
                Kind::AnnotatedType {
                    annos,
                    underlying: w,
                },
                s,
            ));
        }
        let t = self.unannotated_type()?;
        if annos.is_empty() {
            Ok(t)
        } else {
            Ok(self.insert_annotations(annos, t, s))
        }
    }

    fn pos_after(&self, annos: &[Id]) -> usize {
        // Position of the token after the last annotation.
        let end = self.nodes[*annos.last().unwrap()].end;
        self.toks
            .iter()
            .find(|t| t.pos >= end)
            .map(|t| t.pos)
            .unwrap_or(end)
    }

    /// `{ [annos] [] }`
    fn brackets_opt(&mut self, t: Id) -> R<Id> {
        let m = self.mark();
        let annos = self.type_annotations_opt()?;
        if self.is("[") && self.is_at(1, "]") {
            self.next();
            self.next();
            let inner = self.brackets_opt(t)?;
            let start = self.start(t);
            let arr = self.mk(Kind::ArrayType { elem: inner }, start);
            if annos.is_empty() {
                Ok(arr)
            } else {
                Ok(self.mk(
                    Kind::AnnotatedType {
                        annos,
                        underlying: arr,
                    },
                    start,
                ))
            }
        } else {
            self.reset(m);
            Ok(t)
        }
    }

    // ---- statements ----

    fn block(&mut self) -> R<Id> {
        let s = self.pos();
        self.block_with(s, false)
    }

    fn block_with(&mut self, start: usize, is_static: bool) -> R<Id> {
        if is_static {
            // `static` already consumed as a modifier.
        }
        self.accept("{")?;
        let stmts = self.block_statements()?;
        self.accept("}")?;
        Ok(self.mk(Kind::Block { is_static, stmts }, start))
    }

    fn block_statements(&mut self) -> R<Vec<Id>> {
        let mut v = Vec::new();
        loop {
            if self.is("}") || self.kind(0) == TK::Eof {
                break;
            }
            if self.is("case")
                || (self.is("default") && (self.is_at(1, ":") || self.is_at(1, "->")))
            {
                break;
            }
            v.extend(self.block_statement()?);
        }
        Ok(v)
    }

    fn block_statement(&mut self) -> R<Vec<Id>> {
        let start = self.pos();
        match self.text(0) {
            "{" | "if" | "for" | "while" | "do" | "try" | "switch" | "synchronized" | "return"
            | "throw" | "break" | "continue" | ";" | "assert"
                if self.kind(0) != TK::StringLit && self.kind(0) != TK::CharLit =>
            {
                return Ok(vec![self.statement()?]);
            }
            "@" | "final" if self.kind(0) != TK::Ident => {
                let mods = self.modifiers_opt()?;
                if self.is_type_decl_start() {
                    return Ok(vec![self.type_decl(mods)?]);
                }
                let ty = self.parse_type()?;
                return self.local_var_decls(start, mods, ty);
            }
            "abstract" | "strictfp" | "static" | "class" | "interface" | "enum"
                if self.kind(0) == TK::Keyword =>
            {
                let mods = self.modifiers_opt()?;
                return Ok(vec![self.type_decl(mods)?]);
            }
            _ => {}
        }
        if self.is("yield") && self.kind(0) == TK::Ident && self.is_yield_statement() {
            self.next();
            let value = self.expression()?;
            self.accept(";")?;
            return Ok(vec![self.mk(Kind::Yield { value }, start)]);
        }
        if self.is_non_sealed_start(0) || self.is_sealed_start(0) {
            let mods = self.modifiers_opt()?;
            return Ok(vec![self.type_decl(mods)?]);
        }
        if self.is_record_start() && (self.is_at(2, "(") || self.is_at(2, "<")) {
            let mods = self.empty_mods();
            return Ok(vec![self.type_decl(mods)?]);
        }
        // Labeled statement
        if (self.is_ident(0) || self.is("_")) && self.is_at(1, ":") && !self.is_at(1, "::") {
            let label = self.ident()?;
            self.accept(":")?;
            let body = self.statement()?;
            return Ok(vec![self.mk(Kind::Labeled { label, body }, start)]);
        }
        // Local variable declaration?
        if let Some(ty) = self.try_decl_type()? {
            let mods = self.empty_mods();
            return self.local_var_decls(start, mods, ty);
        }
        let expr = self.expression()?;
        self.accept(";")?;
        Ok(vec![self.mk(Kind::ExprStmt { expr }, start)])
    }

    /// Speculatively parses a type followed by an identifier (start of a declaration). On success
    /// the type is consumed and returned; otherwise the parser is reset.
    fn try_decl_type(&mut self) -> R<Option<Id>> {
        if !(self.is_ident(0)
            || (self.kind(0) == TK::Keyword
                && PRIMITIVES.contains(&self.text(0))
                && self.text(0) != "void")
            || self.is("@"))
        {
            return Ok(None);
        }
        let m = self.mark_full();
        match self.parse_type() {
            Ok(t) if self.is_lax_ident(0) && !(self.is("instanceof")) => Ok(Some(t)),
            _ => {
                self.reset(m);
                Ok(None)
            }
        }
    }

    fn is_yield_statement(&self) -> bool {
        let next = self.tok(1);
        let nt = self.text_of(next);
        match next.kind {
            TK::StringLit
            | TK::CharLit
            | TK::IntLit
            | TK::LongLit
            | TK::FloatLit
            | TK::DoubleLit
            | TK::Ident => true,
            TK::Keyword => matches!(
                nt,
                "null"
                    | "_"
                    | "true"
                    | "false"
                    | "new"
                    | "switch"
                    | "this"
                    | "super"
                    | "byte"
                    | "char"
                    | "short"
                    | "int"
                    | "long"
                    | "float"
                    | "double"
                    | "void"
                    | "boolean"
            ),
            TK::Op => match nt {
                "+" | "-" => true,
                "++" | "--" => !self.is_at(2, ";"),
                "!" | "~" => !self.is_at(1, ";"),
                "(" => {
                    let mut lookahead = 2;
                    let mut balance = 1;
                    let mut has_comma = false;
                    let mut in_type_args = false;
                    let mut last = self.tok(lookahead);
                    while self.tok(lookahead).kind != TK::Eof && balance != 0 {
                        last = self.tok(lookahead);
                        match self.text_of(last) {
                            "(" => balance += 1,
                            ")" => balance -= 1,
                            "," if balance == 1 && !in_type_args => has_comma = true,
                            "<" => in_type_args = true,
                            ">" => in_type_args = false,
                            _ => {}
                        }
                        lookahead += 1;
                    }
                    let l = self.tok(lookahead);
                    let _ = last;
                    (!has_comma && lookahead != 3) || self.text_of(l) == "->"
                }
                ";" => true,
                _ => false,
            },
            _ => false,
        }
    }

    fn local_var_decls(&mut self, start: usize, mods: Id, ty: Id) -> R<Vec<Id>> {
        let name = self.ident()?;
        let mut defs = Vec::new();
        self.var_declarators_rest(start, mods, ty, name, &mut defs, true)?;
        self.accept(";")?;
        let last = *defs.last().unwrap();
        self.set_end(last, self.prev_end);
        Ok(defs)
    }

    fn par_expression(&mut self) -> R<Id> {
        let s = self.pos();
        self.accept("(")?;
        let e = self.expression()?;
        self.accept(")")?;
        Ok(self.mk(Kind::Parens { expr: e }, s))
    }

    /// A statement that is not a declaration (javac's parseStatementAsBlock / parseSimpleStatement).
    fn statement(&mut self) -> R<Id> {
        let start = self.pos();
        if matches!(self.kind(0), TK::StringLit | TK::CharLit) {
            return self.expression_statement();
        }
        match self.text(0) {
            "{" => self.block(),
            ";" => {
                self.next();
                Ok(self.mk(Kind::Empty, start))
            }
            "if" => {
                self.next();
                let cond = self.par_expression()?;
                let then = self.statement()?;
                let els = if self.eat("else") {
                    Some(self.statement()?)
                } else {
                    None
                };
                Ok(self.mk(Kind::If { cond, then, els }, start))
            }
            "while" => {
                self.next();
                let cond = self.par_expression()?;
                let body = self.statement()?;
                Ok(self.mk(Kind::While { cond, body }, start))
            }
            "do" => {
                self.next();
                let body = self.statement()?;
                self.accept("while")?;
                let cond = self.par_expression()?;
                self.accept(";")?;
                Ok(self.mk(Kind::DoWhile { body, cond }, start))
            }
            "for" => self.for_statement(),
            "try" => self.try_statement(),
            "switch" if self.kind(0) == TK::Keyword => {
                self.next();
                let selector = self.par_expression()?;
                let cases = self.switch_body(false)?;
                Ok(self.mk(Kind::Switch { selector, cases }, start))
            }
            "synchronized" if self.kind(0) == TK::Keyword => {
                self.next();
                let lock = self.par_expression()?;
                let block = self.block()?;
                Ok(self.mk(Kind::Synchronized { lock, block }, start))
            }
            "return" => {
                self.next();
                let expr = if self.is(";") {
                    None
                } else {
                    Some(self.expression()?)
                };
                self.accept(";")?;
                Ok(self.mk(Kind::Return { expr }, start))
            }
            "throw" => {
                self.next();
                let expr = self.expression()?;
                self.accept(";")?;
                Ok(self.mk(Kind::Throw { expr }, start))
            }
            "break" | "continue" => {
                let is_break = self.text(0) == "break";
                self.next();
                let label = if self.is_ident(0) || self.is("_") {
                    Some(self.ident()?)
                } else {
                    None
                };
                self.accept(";")?;
                Ok(self.mk(
                    if is_break {
                        Kind::Break { label }
                    } else {
                        Kind::Continue { label }
                    },
                    start,
                ))
            }
            "assert" if self.kind(0) == TK::Keyword => {
                self.next();
                let cond = self.expression()?;
                let detail = if self.eat(":") {
                    Some(self.expression()?)
                } else {
                    None
                };
                self.accept(";")?;
                Ok(self.mk(Kind::Assert { cond, detail }, start))
            }
            _ => {
                if self.is("yield") && self.kind(0) == TK::Ident && self.is_yield_statement() {
                    self.next();
                    let value = self.expression()?;
                    self.accept(";")?;
                    return Ok(self.mk(Kind::Yield { value }, start));
                }
                if (self.is_ident(0) || self.is("_")) && self.is_at(1, ":") {
                    let label = self.ident()?;
                    self.accept(":")?;
                    let body = self.statement()?;
                    return Ok(self.mk(Kind::Labeled { label, body }, start));
                }
                // javac reports declarations here as errors; accept them like blockStatement.
                let v = self.block_statement()?;
                if v.len() == 1 {
                    Ok(v[0])
                } else {
                    Err(FormatError::at(
                        self.src,
                        start,
                        "variable declaration not allowed here",
                    ))
                }
            }
        }
    }

    fn expression_statement(&mut self) -> R<Id> {
        let start = self.pos();
        let expr = self.expression()?;
        self.accept(";")?;
        Ok(self.mk(Kind::ExprStmt { expr }, start))
    }

    fn for_statement(&mut self) -> R<Id> {
        let start = self.pos();
        self.accept("for")?;
        self.accept("(")?;
        let mut init = Vec::new();
        if !self.is(";") {
            let vstart = self.pos();
            let decl = if self.is("final") || self.is("@") {
                let mods = self.modifiers_opt()?;
                let ty = self.parse_type()?;
                Some((mods, ty))
            } else {
                self.try_decl_type()?.map(|ty| (self.empty_mods(), ty))
            };
            if let Some((mods, ty)) = decl {
                let name = self.ident()?;
                if self.is(":") {
                    let vty = self.brackets_opt(ty)?;
                    let vty = if self.is_var_type(vty) {
                        None
                    } else {
                        Some(vty)
                    };
                    let var = self.mk(
                        Kind::Variable(Box::new(VarDecl {
                            mods,
                            ty: vty,
                            name,
                            name_expr: None,
                            init: None,
                            is_enum_constant: false,
                        })),
                        vstart,
                    );
                    self.accept(":")?;
                    let expr = self.expression()?;
                    self.accept(")")?;
                    let body = self.statement()?;
                    return Ok(self.mk(Kind::ForEach { var, expr, body }, start));
                }
                self.var_declarators_rest(vstart, mods, ty, name, &mut init, true)?;
            } else {
                loop {
                    let s = self.pos();
                    let expr = self.expression()?;
                    init.push(self.mk(Kind::ExprStmt { expr }, s));
                    if !self.eat(",") {
                        break;
                    }
                }
            }
        }
        self.accept(";")?;
        let cond = if self.is(";") {
            None
        } else {
            Some(self.expression()?)
        };
        self.accept(";")?;
        let mut update = Vec::new();
        if !self.is(")") {
            loop {
                let s = self.pos();
                let expr = self.expression()?;
                update.push(self.mk(Kind::ExprStmt { expr }, s));
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.accept(")")?;
        let body = self.statement()?;
        Ok(self.mk(
            Kind::For {
                init,
                cond,
                update,
                body,
            },
            start,
        ))
    }

    fn try_statement(&mut self) -> R<Id> {
        let start = self.pos();
        self.accept("try")?;
        let mut resources = Vec::new();
        if self.eat("(") {
            loop {
                if self.is(")") {
                    break;
                }
                resources.push(self.resource()?);
                if !self.eat(";") {
                    break;
                }
            }
            self.accept(")")?;
        }
        let block = self.block()?;
        let mut catches = Vec::new();
        while self.is("catch") {
            let cs = self.pos();
            self.next();
            self.accept("(")?;
            let mods = self.modifiers_opt()?;
            let pstart = if self.nodes[mods].start != NOPOS {
                self.nodes[mods].start
            } else {
                self.pos()
            };
            let first = self.parse_type()?;
            let ty = if self.is("|") {
                let mut alts = vec![first];
                while self.eat("|") {
                    alts.push(self.parse_type()?);
                }
                let s = self.start(first);
                self.mk(Kind::UnionType { alts }, s)
            } else {
                first
            };
            let name = self.ident()?;
            let param = self.mk(
                Kind::Variable(Box::new(VarDecl {
                    mods,
                    ty: Some(ty),
                    name,
                    name_expr: None,
                    init: None,
                    is_enum_constant: false,
                })),
                pstart,
            );
            self.accept(")")?;
            let block = self.block()?;
            catches.push(self.mk(Kind::Catch { param, block }, cs));
        }
        let finally = if self.eat("finally") {
            Some(self.block()?)
        } else {
            None
        };
        if catches.is_empty() && finally.is_none() && resources.is_empty() {
            return Err(FormatError::at(
                self.src,
                start,
                "'try' without 'catch', 'finally' or resource declarations",
            ));
        }
        Ok(self.mk(
            Kind::Try {
                resources,
                block,
                catches,
                finally,
            },
            start,
        ))
    }

    fn resource(&mut self) -> R<Id> {
        let start = self.pos();
        let decl = if self.is("final") || self.is("@") {
            let mods = self.modifiers_opt()?;
            let ty = self.parse_type()?;
            Some((mods, ty))
        } else {
            self.try_decl_type()?.map(|ty| (self.empty_mods(), ty))
        };
        if let Some((mods, ty)) = decl {
            let name = self.ident()?;
            self.accept("=")?;
            let init = self.expression()?;
            let ty = if self.is_var_type(ty) { None } else { Some(ty) };
            return Ok(self.mk(
                Kind::Variable(Box::new(VarDecl {
                    mods,
                    ty,
                    name,
                    name_expr: None,
                    init: Some(init),
                    is_enum_constant: false,
                })),
                start,
            ));
        }
        self.expression()
    }

    /// `{ cases }` of a switch statement or expression.
    fn switch_body(&mut self, is_expr: bool) -> R<Vec<Id>> {
        self.accept("{")?;
        let mut cases = Vec::new();
        while !self.is("}") {
            let start = self.pos();
            let mut labels = Vec::new();
            if self.is("default") {
                let s = self.pos();
                self.next();
                labels.push(self.mk(Kind::DefaultLabel, s));
            } else if self.is("case") {
                self.next();
                loop {
                    labels.push(self.case_label()?);
                    if !self.eat(",") {
                        break;
                    }
                }
            } else {
                return Err(self.expected("'case', 'default', or '}'"));
            }
            let guard = if self.is("when") && self.kind(0) == TK::Ident {
                self.next();
                Some(self.expr_no_lambda()?)
            } else {
                None
            };
            if self.eat("->") {
                let body;
                let stmts;
                if self.is("{") {
                    body = self.block()?;
                    stmts = vec![body];
                } else if self.is("throw") {
                    body = self.statement()?;
                    stmts = vec![body];
                } else if is_expr {
                    let e = self.expression()?;
                    self.accept(";")?;
                    body = e;
                    stmts = Vec::new();
                } else {
                    body = self.expression_statement()?;
                    stmts = vec![body];
                }
                cases.push(self.mk(
                    Kind::Case {
                        labels,
                        guard,
                        rule: true,
                        stmts,
                        body: Some(body),
                    },
                    start,
                ));
            } else {
                self.accept(":")?;
                let stmts = self.block_statements()?;
                cases.push(self.mk(
                    Kind::Case {
                        labels,
                        guard,
                        rule: false,
                        stmts,
                        body: None,
                    },
                    start,
                ));
            }
        }
        self.accept("}")?;
        Ok(cases)
    }

    fn case_label(&mut self) -> R<Id> {
        let s = self.pos();
        if self.is("default") {
            self.next();
            return Ok(self.mk(Kind::DefaultLabel, s));
        }
        if self.is_pattern_start() {
            let pattern = self.pattern()?;
            return Ok(self.mk(Kind::PatternLabel { pattern }, s));
        }
        let expr = self.expr_no_lambda()?;
        Ok(self.mk(Kind::ConstantLabel { expr }, s))
    }

    /// Whether a pattern (rather than a constant expression) starts here.
    fn is_pattern_start(&mut self) -> bool {
        if self.is("final") || self.is("@") {
            return true;
        }
        if self.is("_") {
            return true;
        }
        let m = self.mark_full();
        let r = match self.parse_type() {
            Ok(_) => self.is_lax_ident(0) || self.is("("),
            Err(_) => false,
        };
        self.reset(m);
        r
    }

    fn pattern(&mut self) -> R<Id> {
        let s = self.pos();
        if self.is("_") && !self.is_at(1, "(") {
            self.next();
            return Ok(self.mk(Kind::AnyPattern, s));
        }
        let mods = self.modifiers_opt()?;
        let ty = self.parse_type()?;
        if self.is("(") {
            self.next();
            let mut nested = Vec::new();
            if !self.is(")") {
                loop {
                    nested.push(self.pattern()?);
                    if !self.eat(",") {
                        break;
                    }
                }
            }
            self.accept(")")?;
            return Ok(self.mk(
                Kind::RecordPattern {
                    deconstructor: ty,
                    nested,
                },
                s,
            ));
        }
        let name = self.ident()?;
        let vstart = if self.nodes[mods].start != NOPOS {
            self.nodes[mods].start
        } else {
            self.start(ty)
        };
        let ty = if self.is_var_type(ty) { None } else { Some(ty) };
        let var = self.mk(
            Kind::Variable(Box::new(VarDecl {
                mods,
                ty,
                name,
                name_expr: None,
                init: None,
                is_enum_constant: false,
            })),
            vstart,
        );
        Ok(self.mk(Kind::BindingPattern { var }, s))
    }

    // ---- expressions ----

    pub fn expression(&mut self) -> R<Id> {
        self.expr_full(true, true)
    }

    fn expr_no_lambda(&mut self) -> R<Id> {
        self.expr_full(true, false)
    }

    fn expr_no_lambda_assign(&mut self) -> R<Id> {
        self.expr_full(false, true)
    }

    fn expr_full(&mut self, allow_assign: bool, allow_lambda: bool) -> R<Id> {
        let saved = self.no_lambda;
        if !allow_lambda {
            self.no_lambda = true;
        }
        let r = self.expr_full_inner(allow_assign);
        self.no_lambda = saved;
        r
    }

    fn expr_full_inner(&mut self, allow_assign: bool) -> R<Id> {
        let lhs = self.conditional()?;
        if allow_assign {
            let t = self.tok(0);
            if t.kind == TK::Op {
                let op = self.text_of(t);
                let cop: Option<&'static str> = match op {
                    "=" => Some("="),
                    "+=" => Some("+="),
                    "-=" => Some("-="),
                    "*=" => Some("*="),
                    "/=" => Some("/="),
                    "%=" => Some("%="),
                    "&=" => Some("&="),
                    "|=" => Some("|="),
                    "^=" => Some("^="),
                    "<<=" => Some("<<="),
                    ">>=" => Some(">>="),
                    ">>>=" => Some(">>>="),
                    _ => None,
                };
                if let Some(cop) = cop {
                    self.next();
                    let rhs = self.expression()?;
                    let s = self.start(lhs);
                    return Ok(if cop == "=" {
                        self.mk(Kind::Assign { lhs, rhs }, s)
                    } else {
                        self.mk(Kind::CompoundAssign { op: cop, lhs, rhs }, s)
                    });
                }
            }
        }
        Ok(lhs)
    }

    fn conditional(&mut self) -> R<Id> {
        let cond = self.binary(4)?;
        if self.is("?") {
            self.next();
            let t = self.term_or_lambda()?;
            self.accept(":")?;
            let f = self.conditional_rhs()?;
            let s = self.start(cond);
            return Ok(self.mk(Kind::Conditional { cond, t, f }, s));
        }
        Ok(cond)
    }

    fn conditional_rhs(&mut self) -> R<Id> {
        if self.lambda_ahead() {
            return self.lambda();
        }
        self.conditional()
    }

    fn term_or_lambda(&mut self) -> R<Id> {
        // javac parses the true branch with term() (allowing assignment).
        self.expression()
    }

    fn binary(&mut self, min_prec: u8) -> R<Id> {
        let mut lhs = self.unary()?;
        loop {
            let t = self.tok(0);
            if t.kind != TK::Op && !(t.kind == TK::Keyword && self.text_of(t) == "instanceof") {
                break;
            }
            let op = self.text_of(t);
            let Some((prec, name)) = binop(op) else { break };
            if prec < min_prec {
                break;
            }
            self.next();
            let s = self.start(lhs);
            if name == "instanceof" {
                let m = self.mark_full();
                let tstart = self.pos();
                let mods = self.modifiers_opt()?;
                let ty = self.unannotated_type()?;
                let pattern = if self.is_lax_ident(0) || self.is("(") {
                    self.reset(m);
                    self.pattern()?
                } else {
                    let annos = self.ast_mods_annotations(mods);
                    if annos.is_empty() {
                        ty
                    } else {
                        self.insert_annotations(annos, ty, tstart)
                    }
                };
                lhs = self.mk(Kind::InstanceOf { expr: lhs, pattern }, s);
                continue;
            }
            let rhs = self.binary(prec + 1)?;
            lhs = self.mk(Kind::Binary { op: name, lhs, rhs }, s);
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> R<Id> {
        let s = self.pos();
        let t = self.tok(0);
        if t.kind == TK::Op {
            let op = match self.text_of(t) {
                "++" => Some(UnaryOp::PreInc),
                "--" => Some(UnaryOp::PreDec),
                "!" => Some(UnaryOp::Not),
                "~" => Some(UnaryOp::Compl),
                "+" => Some(UnaryOp::Plus),
                "-" => Some(UnaryOp::Minus),
                _ => None,
            };
            if let Some(op) = op {
                self.next();
                if op == UnaryOp::Minus && matches!(self.kind(0), TK::IntLit | TK::LongLit) && {
                    let b = self.text(0).as_bytes()[0];
                    (b'1'..=b'9').contains(&b)
                } {
                    let lit = if self.kind(0) == TK::IntLit {
                        LitKind::Int
                    } else {
                        LitKind::Long
                    };
                    self.next();
                    let e = self.mk(Kind::Literal { lit }, s);
                    return self.postfix(e);
                }
                let e = self.unary()?;
                return Ok(self.mk(Kind::Unary { op, expr: e }, s));
            }
            if self.text_of(t) == "(" {
                match self.analyze_parens() {
                    Parens::Cast => {
                        self.next();
                        let first = self.parse_type()?;
                        let ty = if self.is("&") {
                            let mut bounds = vec![first];
                            while self.eat("&") {
                                bounds.push(self.parse_type()?);
                            }
                            let bs = self.start(first);
                            self.mk(Kind::IntersectionType { bounds }, bs)
                        } else {
                            first
                        };
                        self.accept(")")?;
                        let expr = if self.lambda_ahead() {
                            self.lambda()?
                        } else {
                            self.unary()?
                        };
                        return Ok(self.mk(Kind::TypeCast { ty, expr }, s));
                    }
                    Parens::Lambda if !self.no_lambda => return self.lambda(),
                    Parens::Lambda => {}
                    Parens::Paren => {}
                }
            }
        }
        if self.lambda_ahead() {
            return self.lambda();
        }
        let p = self.primary()?;
        self.postfix(p)
    }

    fn postfix(&mut self, mut e: Id) -> R<Id> {
        loop {
            if self.is("++") || self.is("--") {
                let op = if self.is("++") {
                    UnaryOp::PostInc
                } else {
                    UnaryOp::PostDec
                };
                self.next();
                let s = self.start(e);
                e = self.mk(Kind::Unary { op, expr: e }, s);
            } else {
                return Ok(e);
            }
        }
    }

    fn lambda_ahead(&self) -> bool {
        !self.no_lambda
            && (((self.is_ident(0) || self.is("_")) && self.is_at(1, "->"))
                || (self.is("(") && matches!(self.analyze_parens(), Parens::Lambda)))
    }

    fn lambda(&mut self) -> R<Id> {
        let s = self.pos();
        let mut params = Vec::new();
        if self.is("(") {
            self.next();
            if !self.is(")") {
                loop {
                    let ps = self.pos();
                    if (self.is_ident(0) || self.is("_"))
                        && (self.is_at(1, ",") || self.is_at(1, ")"))
                    {
                        let name = self.ident()?;
                        let mods = self.empty_mods();
                        params.push(self.mk(
                            Kind::Variable(Box::new(VarDecl {
                                mods,
                                ty: None,
                                name,
                                name_expr: None,
                                init: None,
                                is_enum_constant: false,
                            })),
                            ps,
                        ));
                    } else {
                        params.push(self.formal_param()?);
                    }
                    if !self.eat(",") {
                        break;
                    }
                }
            }
            self.accept(")")?;
        } else {
            let name = self.ident()?;
            let mods = self.empty_mods();
            params.push(self.mk(
                Kind::Variable(Box::new(VarDecl {
                    mods,
                    ty: None,
                    name,
                    name_expr: None,
                    init: None,
                    is_enum_constant: false,
                })),
                s,
            ));
        }
        self.accept("->")?;
        let body = if self.is("{") {
            self.block()?
        } else {
            self.expression()?
        };
        Ok(self.mk(Kind::Lambda { params, body }, s))
    }

    fn analyze_parens(&self) -> Parens {
        let mut depth: i32 = 0;
        let mut ty = false;
        let mut default = Parens::Paren;
        let mut la = 0usize;
        loop {
            let t = self.tok(la);
            let txt = self.text_of(t);
            let kw = t.kind == TK::Keyword;
            let peek = |k: usize, s: &str| self.is_at(la + k, s);
            match t.kind {
                TK::Eof => return default,
                TK::Op => match txt {
                    "," => ty = true,
                    "." | "&" => {}
                    "?" => {
                        if peek(1, "extends") || peek(1, "super") {
                            ty = true;
                        }
                    }
                    "(" => {
                        if la != 0 {
                            return Parens::Paren;
                        } else if peek(1, ")") {
                            return Parens::Lambda;
                        }
                    }
                    ")" => {
                        if ty {
                            return Parens::Cast;
                        }
                        let n = self.tok(la + 1);
                        let nt = self.text_of(n);
                        return match n.kind {
                            TK::IntLit
                            | TK::LongLit
                            | TK::FloatLit
                            | TK::DoubleLit
                            | TK::CharLit
                            | TK::StringLit
                            | TK::Ident => Parens::Cast,
                            TK::Op if matches!(nt, "!" | "~" | "(") => Parens::Cast,
                            TK::Keyword
                                if matches!(
                                    nt,
                                    "this"
                                        | "super"
                                        | "true"
                                        | "false"
                                        | "null"
                                        | "new"
                                        | "assert"
                                        | "enum"
                                        | "_"
                                        | "switch"
                                        | "byte"
                                        | "short"
                                        | "char"
                                        | "int"
                                        | "long"
                                        | "float"
                                        | "double"
                                        | "boolean"
                                        | "void"
                                ) =>
                            {
                                Parens::Cast
                            }
                            _ => default,
                        };
                    }
                    "..." => return Parens::Lambda,
                    "@" => {
                        ty = true;
                        la = self.skip_annotation(la);
                    }
                    "[" => {
                        if peek(1, "]") && self.is_lax_ident(la + 2) {
                            return Parens::Lambda;
                        } else if peek(1, "]") && (peek(2, ")") || peek(2, "&")) {
                            return Parens::Cast;
                        } else if peek(1, "]") {
                            ty = true;
                            la += 1;
                        } else {
                            return Parens::Paren;
                        }
                    }
                    "<" => depth += 1,
                    ">>>" | ">>" | ">" => {
                        depth -= txt.len() as i32;
                        if depth == 0 {
                            if peek(1, ")") || peek(1, "&") {
                                return Parens::Cast;
                            } else if (self.is_lax_ident(la + 1) && peek(2, ","))
                                || (self.is_lax_ident(la + 1) && peek(2, ")") && peek(3, "->"))
                                || peek(1, "...")
                            {
                                return Parens::Lambda;
                            }
                            ty = true;
                        } else if depth < 0 {
                            return Parens::Paren;
                        }
                    }
                    _ => return default,
                },
                TK::Keyword if kw && matches!(txt, "extends" | "super") => {}
                TK::Keyword
                    if matches!(
                        txt,
                        "byte"
                            | "short"
                            | "int"
                            | "long"
                            | "float"
                            | "double"
                            | "boolean"
                            | "char"
                            | "void"
                    ) =>
                {
                    if peek(1, ")") {
                        return Parens::Cast;
                    } else if self.is_lax_ident(la + 1) {
                        return Parens::Lambda;
                    }
                }
                TK::Keyword if txt == "final" => return Parens::Lambda,
                TK::Ident | TK::Keyword
                    if t.kind == TK::Ident || matches!(txt, "_" | "assert" | "enum") =>
                {
                    if self.is_lax_ident(la + 1) || (peek(1, ")") && peek(2, "->")) {
                        return Parens::Lambda;
                    } else if depth == 0 && peek(1, ",") {
                        default = Parens::Lambda;
                    }
                    ty = false;
                }
                _ => return default,
            }
            la += 1;
        }
    }

    fn skip_annotation(&self, mut la: usize) -> usize {
        la += 1; // '@'
        la += 1; // first ident
        while self.is_at(la, ".") {
            la += 2;
        }
        if self.is_at(la, "(") {
            let mut nesting = 0;
            loop {
                let t = self.tok(la);
                if t.kind == TK::Eof {
                    return la;
                }
                match self.text_of(t) {
                    "(" => nesting += 1,
                    ")" => {
                        nesting -= 1;
                        if nesting == 0 {
                            return la;
                        }
                    }
                    _ => {}
                }
                la += 1;
            }
        }
        la - 1
    }

    fn arguments(&mut self) -> R<Vec<Id>> {
        let saved = self.no_lambda;
        self.no_lambda = false;
        let r = self.arguments_inner();
        self.no_lambda = saved;
        r
    }

    fn arguments_inner(&mut self) -> R<Vec<Id>> {
        self.accept("(")?;
        let mut args = Vec::new();
        if !self.is(")") {
            loop {
                args.push(self.expression()?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.accept(")")?;
        Ok(args)
    }

    fn primary(&mut self) -> R<Id> {
        let s = self.pos();
        let t = self.tok(0);
        let txt = self.text_of(t);
        let mut e = match t.kind {
            TK::IntLit
            | TK::LongLit
            | TK::FloatLit
            | TK::DoubleLit
            | TK::CharLit
            | TK::StringLit => {
                let lit = match t.kind {
                    TK::IntLit => LitKind::Int,
                    TK::LongLit => LitKind::Long,
                    TK::FloatLit => LitKind::Float,
                    TK::DoubleLit => LitKind::Double,
                    TK::CharLit => LitKind::Char,
                    _ => LitKind::String,
                };
                self.next();
                self.mk(Kind::Literal { lit }, s)
            }
            TK::Keyword => match txt {
                "true" | "false" => {
                    self.next();
                    self.mk(Kind::Literal { lit: LitKind::Bool }, s)
                }
                "null" => {
                    self.next();
                    self.mk(Kind::Literal { lit: LitKind::Null }, s)
                }
                "this" | "super" => {
                    self.next();
                    let e = self.mk(
                        Kind::Ident {
                            name: txt.to_string(),
                        },
                        s,
                    );
                    if self.is("(") {
                        let args = self.arguments()?;
                        self.mk(
                            Kind::MethodCall {
                                targs: Vec::new(),
                                select: e,
                                args,
                            },
                            s,
                        )
                    } else {
                        e
                    }
                }
                "new" => self.creator(None)?,
                "switch" => {
                    self.next();
                    let selector = self.par_expression()?;
                    let cases = self.switch_body(true)?;
                    self.mk(Kind::SwitchExpr { selector, cases }, s)
                }
                "_" => {
                    self.next();
                    self.mk(Kind::Ident { name: "_".into() }, s)
                }
                p if PRIMITIVES.contains(&p) => {
                    // int.class, int[].class, int[]::new
                    let ty = self.unannotated_type()?;
                    if self.is("::") {
                        ty
                    } else {
                        self.accept(".")?;
                        self.accept("class")?;
                        self.mk(
                            Kind::Select {
                                expr: ty,
                                name: "class".into(),
                            },
                            s,
                        )
                    }
                }
                _ => return Err(self.expected("illegal start of expression;")),
            },
            TK::Op => match txt {
                "(" => {
                    self.next();
                    let inner = self.expression()?;
                    self.accept(")")?;
                    self.mk(Kind::Parens { expr: inner }, s)
                }
                "@" => {
                    // annotated type in expression position, e.g. `@A Foo::bar` (rare)
                    self.parse_type()?
                }
                _ => return Err(FormatError::at(self.src, s, "illegal start of expression")),
            },
            TK::Ident => {
                if self.is_at(1, "<") && self.generic_member_ref_ahead_at(1) {
                    // Generic type for a method reference: Foo<T>::bar
                    self.parse_type()?
                } else {
                    let n = self.ident()?;
                    let id = self.mk(Kind::Ident { name: n }, s);
                    if self.is("(") {
                        let args = self.arguments()?;
                        self.mk(
                            Kind::MethodCall {
                                targs: Vec::new(),
                                select: id,
                                args,
                            },
                            s,
                        )
                    } else if self.is("[") && self.is_at(1, "]") {
                        // Foo[].class or Foo[]::new
                        let ty = self.brackets_opt(id)?;
                        if self.is("::") {
                            ty
                        } else {
                            self.accept(".")?;
                            self.accept("class")?;
                            self.mk(
                                Kind::Select {
                                    expr: ty,
                                    name: "class".into(),
                                },
                                s,
                            )
                        }
                    } else {
                        id
                    }
                }
            }
            TK::Eof => return Err(self.expected("expression")),
        };
        // selectors
        loop {
            if self.is(".") {
                self.next();
                if self.is("<") {
                    let targs = self.type_args(false)?;
                    let n = if self.is("super") || self.is("this") {
                        {
                            let t = self.next();
                            self.text_of(t)
                        }
                        .to_string()
                    } else {
                        self.ident()?
                    };
                    let sel = self.mk(Kind::Select { expr: e, name: n }, s);
                    let args = self.arguments()?;
                    e = self.mk(
                        Kind::MethodCall {
                            targs,
                            select: sel,
                            args,
                        },
                        s,
                    );
                    continue;
                }
                if self.is("new") {
                    e = self.creator(Some(e))?;
                    continue;
                }
                let n = if self.is("class") || self.is("this") || self.is("super") {
                    {
                        let t = self.next();
                        self.text_of(t)
                    }
                    .to_string()
                } else {
                    // type annotations in qualified names: a.@A B (rare)
                    if self.is("@") {
                        let annos = self.type_annotations_opt()?;
                        let n = self.ident()?;
                        let sel = self.mk(Kind::Select { expr: e, name: n }, s);
                        e = self.mk(
                            Kind::AnnotatedType {
                                annos,
                                underlying: sel,
                            },
                            s,
                        );
                        continue;
                    }
                    self.ident()?
                };
                let sel = self.mk(Kind::Select { expr: e, name: n }, s);
                if self.is("(") {
                    let args = self.arguments()?;
                    e = self.mk(
                        Kind::MethodCall {
                            targs: Vec::new(),
                            select: sel,
                            args,
                        },
                        s,
                    );
                } else if self.is("<") && self.generic_member_ref_ahead_at(0) {
                    let args = self.type_args(false)?;
                    e = self.mk(Kind::ParameterizedType { base: sel, args }, s);
                } else if self.is("[") && self.is_at(1, "]") {
                    let ty = self.brackets_opt(sel)?;
                    if self.is("::") {
                        e = ty;
                    } else {
                        self.accept(".")?;
                        self.accept("class")?;
                        e = self.mk(
                            Kind::Select {
                                expr: ty,
                                name: "class".into(),
                            },
                            s,
                        );
                    }
                } else {
                    e = sel;
                }
            } else if self.is("[") {
                self.next();
                let index = self.expression()?;
                self.accept("]")?;
                e = self.mk(Kind::ArrayAccess { expr: e, index }, s);
            } else if self.is("::") {
                self.next();
                let targs = if self.is("<") {
                    self.type_args(false)?
                } else {
                    Vec::new()
                };
                let (name, is_new) = if self.eat("new") {
                    ("new".to_string(), true)
                } else {
                    (self.ident()?, false)
                };
                e = self.mk(
                    Kind::MemberRef {
                        expr: e,
                        name,
                        is_new,
                        targs,
                    },
                    s,
                );
            } else {
                break;
            }
        }
        Ok(e)
    }

    /// Whether `< ... >` at token offset `k` is followed by `::` (javac's isUnboundMemberRef).
    fn generic_member_ref_ahead_at(&self, k: usize) -> bool {
        ViewParser {
            parser: self,
            offset: k,
        }
        .generic_member_ref_ahead()
    }

    /// `new` creator; `encl` is the enclosing instance for `a.new Inner()`.
    fn creator(&mut self, encl: Option<Id>) -> R<Id> {
        let s = match encl {
            Some(e) => self.start(e),
            None => self.pos(),
        };
        self.accept("new")?;
        let targs = if self.is("<") {
            self.type_args(false)?
        } else {
            Vec::new()
        };
        let tstart = self.pos();
        let annos = self.type_annotations_opt()?;
        if self.kind(0) == TK::Keyword && PRIMITIVES.contains(&self.text(0)) {
            let n = self.text(0).to_string();
            self.next();
            let mut elem = self.mk(Kind::PrimitiveType { name: n }, tstart);
            if !annos.is_empty() {
                elem = self.mk(
                    Kind::AnnotatedType {
                        annos,
                        underlying: elem,
                    },
                    tstart,
                );
            }
            return self.array_creator_rest(s, elem);
        }
        // class type, possibly with diamond
        let ns = self.pos();
        let n = self.ident()?;
        let mut clazz = self.mk(Kind::Ident { name: n }, ns);
        loop {
            if self.is("<") {
                let args = self.type_args(true)?;
                clazz = self.mk(Kind::ParameterizedType { base: clazz, args }, ns);
            }
            if self.is(".") {
                self.next();
                let a2 = self.type_annotations_opt()?;
                let n = self.ident()?;
                clazz = self.mk(
                    Kind::Select {
                        expr: clazz,
                        name: n,
                    },
                    ns,
                );
                if !a2.is_empty() {
                    clazz = self.mk(
                        Kind::AnnotatedType {
                            annos: a2,
                            underlying: clazz,
                        },
                        ns,
                    );
                }
            } else {
                break;
            }
        }
        if !annos.is_empty() {
            clazz = self.mk(
                Kind::AnnotatedType {
                    annos,
                    underlying: clazz,
                },
                tstart,
            );
        }
        if self.is("[") || self.is("@") {
            return self.array_creator_rest(s, clazz);
        }
        let args = self.arguments()?;
        let mut body = None;
        if self.is("{") {
            let bs = self.pos();
            let mods = self.empty_mods();
            let members = self.class_body("", false, false)?;
            body = Some(self.mk(
                Kind::Class(Box::new(ClassDecl {
                    kind: ClassKind::Class,
                    mods,
                    name: String::new(),
                    tparams: Vec::new(),
                    extends: None,
                    implements: Vec::new(),
                    permits: Vec::new(),
                    components: Vec::new(),
                    members,
                    implicit: false,
                })),
                bs,
            ));
        }
        Ok(self.mk(
            Kind::NewClass {
                encl,
                targs,
                clazz,
                args,
                body,
            },
            s,
        ))
    }

    fn array_creator_rest(&mut self, s: usize, elem: Id) -> R<Id> {
        let first_annos = self.type_annotations_opt()?;
        self.accept("[")?;
        if self.is("]") {
            self.next();
            let elem = self.brackets_opt(elem)?;
            if !self.is("{") {
                return Err(self.expected("array dimension missing"));
            }
            let init = self.array_initializer(Some(elem))?;
            if let Kind::NewArray { dim_annos, .. } = &mut self.nodes[init].kind {
                *dim_annos = vec![first_annos];
            }
            self.nodes[init].start = s;
            return Ok(init);
        }
        let mut dims = vec![self.expression()?];
        let mut dim_annos = vec![first_annos];
        self.accept("]")?;
        let mut elem = elem;
        loop {
            let m = self.mark();
            let annos = self.type_annotations_opt()?;
            if self.is("[") {
                if self.is_at(1, "]") {
                    self.reset(m);
                    elem = self.brackets_opt(elem)?;
                    break;
                }
                self.next();
                dims.push(self.expression()?);
                self.accept("]")?;
                dim_annos.push(annos);
            } else {
                self.reset(m);
                break;
            }
        }
        Ok(self.mk(
            Kind::NewArray {
                elem: Some(elem),
                dims,
                inits: None,
                dim_annos,
            },
            s,
        ))
    }
}

struct ViewParser<'p, 'a> {
    parser: &'p Parser<'a>,
    offset: usize,
}

impl ViewParser<'_, '_> {
    fn generic_member_ref_ahead(&self) -> bool {
        let p = self.parser;
        let mut depth = 0i32;
        let mut la = self.offset;
        loop {
            let t = p.tok(la);
            let txt = p.text_of(t);
            match t.kind {
                TK::Ident => {}
                TK::Keyword
                    if matches!(
                        txt,
                        "extends"
                            | "super"
                            | "byte"
                            | "short"
                            | "int"
                            | "long"
                            | "float"
                            | "double"
                            | "boolean"
                            | "char"
                    ) => {}
                TK::Op => match txt {
                    "?" | "." | "," | "&" | "@" | "[" | "]" => {}
                    "(" => {
                        let mut nest = 0;
                        loop {
                            let t2 = p.tok(la);
                            if t2.kind == TK::Eof {
                                return false;
                            }
                            match p.text_of(t2) {
                                "(" => nest += 1,
                                ")" => {
                                    nest -= 1;
                                    if nest == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            la += 1;
                        }
                    }
                    "<" => depth += 1,
                    ">" | ">>" | ">>>" => {
                        depth -= txt.len() as i32;
                        if depth == 0 {
                            let mut k = la + 1;
                            while p.is_at(k, ".")
                                || p.is_at(k, "[")
                                || p.is_at(k, "]")
                                || p.is_ident(k)
                            {
                                k += 1;
                            }
                            return p.is_at(k, "::");
                        }
                        if depth < 0 {
                            return false;
                        }
                    }
                    _ => return false,
                },
                _ => return false,
            }
            la += 1;
        }
    }
}

#[derive(Clone, Copy)]
enum Parens {
    Cast,
    Lambda,
    Paren,
}

/// Binary operator precedence (javac TreeInfo.opPrec) and canonical name.
fn binop(op: &str) -> Option<(u8, &'static str)> {
    Some(match op {
        "||" => (4, "||"),
        "&&" => (5, "&&"),
        "|" => (6, "|"),
        "^" => (7, "^"),
        "&" => (8, "&"),
        "==" => (9, "=="),
        "!=" => (9, "!="),
        "<" => (10, "<"),
        ">" => (10, ">"),
        "<=" => (10, "<="),
        ">=" => (10, ">="),
        "instanceof" => (10, "instanceof"),
        "<<" => (11, "<<"),
        ">>" => (11, ">>"),
        ">>>" => (11, ">>>"),
        "+" => (12, "+"),
        "-" => (12, "-"),
        "*" => (13, "*"),
        "/" => (13, "/"),
        "%" => (13, "%"),
        _ => return None,
    })
}

/// The precedence of a binary operator name.
pub fn precedence(op: &str) -> u8 {
    binop(op).map(|(p, _)| p).unwrap_or(0)
}
