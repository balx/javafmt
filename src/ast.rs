//! A Java syntax tree shaped like javac's `JCTree`, which google-java-format's visitor walks.
//!
//! Nodes live in an arena (`Ast::nodes`) and refer to each other by index. Every node records the
//! byte offsets of its first and last token (`start`, `end`), matching javac's start and end
//! positions for the constructs google-java-format inspects.

pub type Id = usize;

/// No position (javac's `Position.NOPOS`), used for empty modifiers.
pub const NOPOS: usize = usize::MAX;

#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LitKind {
    Int,
    Long,
    Float,
    Double,
    Char,
    String,
    Bool,
    Null,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WildKind {
    Unbound,
    Extends,
    Super,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    PreInc,
    PreDec,
    PostInc,
    PostDec,
    Plus,
    Minus,
    Not,
    Compl,
}

impl UnaryOp {
    pub fn name(self) -> &'static str {
        match self {
            UnaryOp::PreInc | UnaryOp::PostInc => "++",
            UnaryOp::PreDec | UnaryOp::PostDec => "--",
            UnaryOp::Plus => "+",
            UnaryOp::Minus => "-",
            UnaryOp::Not => "!",
            UnaryOp::Compl => "~",
        }
    }
    pub fn is_postfix(self) -> bool {
        matches!(self, UnaryOp::PostInc | UnaryOp::PostDec)
    }
}

/// Modifier flags.
pub mod flags {
    pub const PUBLIC: u32 = 1;
    pub const PROTECTED: u32 = 1 << 1;
    pub const PRIVATE: u32 = 1 << 2;
    pub const ABSTRACT: u32 = 1 << 3;
    pub const STATIC: u32 = 1 << 4;
    pub const FINAL: u32 = 1 << 5;
    pub const TRANSIENT: u32 = 1 << 6;
    pub const VOLATILE: u32 = 1 << 7;
    pub const SYNCHRONIZED: u32 = 1 << 8;
    pub const NATIVE: u32 = 1 << 9;
    pub const STRICTFP: u32 = 1 << 10;
    pub const DEFAULT: u32 = 1 << 11;
    pub const SEALED: u32 = 1 << 12;
    pub const NON_SEALED: u32 = 1 << 13;

    pub fn from_keyword(s: &str) -> u32 {
        match s {
            "public" => PUBLIC,
            "protected" => PROTECTED,
            "private" => PRIVATE,
            "abstract" => ABSTRACT,
            "static" => STATIC,
            "final" => FINAL,
            "transient" => TRANSIENT,
            "volatile" => VOLATILE,
            "synchronized" => SYNCHRONIZED,
            "native" => NATIVE,
            "strictfp" => STRICTFP,
            "default" => DEFAULT,
            _ => 0,
        }
    }
}

#[derive(Debug)]
pub struct ClassDecl {
    pub kind: ClassKind,
    pub mods: Id,
    pub name: String,
    pub tparams: Vec<Id>,
    pub extends: Option<Id>,
    pub implements: Vec<Id>,
    pub permits: Vec<Id>,
    /// Record header components (javac's generated private fields with the RECORD flag).
    pub components: Vec<Id>,
    pub members: Vec<Id>,
    /// An implicitly declared class (compact source file).
    pub implicit: bool,
}

#[derive(Debug)]
pub struct MethodDecl {
    pub mods: Id,
    pub tparams: Vec<Id>,
    pub ret: Option<Id>,
    /// The method name, or "<init>" for a constructor.
    pub name: String,
    pub params: Vec<Id>,
    pub receiver: Option<Id>,
    pub throws: Vec<Id>,
    pub body: Option<Id>,
    pub default: Option<Id>,
    pub compact_ctor: bool,
}

#[derive(Debug)]
pub struct VarDecl {
    pub mods: Id,
    /// None for `var` or implicitly typed lambda parameters.
    pub ty: Option<Id>,
    pub name: String,
    /// For receiver parameters, the `this` / `Outer.this` expression.
    pub name_expr: Option<Id>,
    pub init: Option<Id>,
    pub is_enum_constant: bool,
}

#[derive(Debug)]
pub enum Kind {
    CompilationUnit {
        pkg: Option<Id>,
        imports: Vec<Id>,
        decls: Vec<Id>,
        module: Option<Id>,
    },
    Package {
        annotations: Vec<Id>,
        name: Id,
    },
    Import {
        is_static: bool,
        is_module: bool,
        name: Id,
    },
    Class(Box<ClassDecl>),
    Method(Box<MethodDecl>),
    Variable(Box<VarDecl>),
    Modifiers {
        flags: u32,
        annotations: Vec<Id>,
    },
    TypeParameter {
        annotations: Vec<Id>,
        name: String,
        bounds: Vec<Id>,
    },
    Block {
        is_static: bool,
        stmts: Vec<Id>,
    },
    Empty,
    Labeled {
        label: String,
        body: Id,
    },
    ExprStmt {
        expr: Id,
    },
    If {
        cond: Id,
        then: Id,
        els: Option<Id>,
    },
    Assert {
        cond: Id,
        detail: Option<Id>,
    },
    Switch {
        selector: Id,
        cases: Vec<Id>,
    },
    SwitchExpr {
        selector: Id,
        cases: Vec<Id>,
    },
    Case {
        labels: Vec<Id>,
        guard: Option<Id>,
        rule: bool,
        stmts: Vec<Id>,
        body: Option<Id>,
    },
    While {
        cond: Id,
        body: Id,
    },
    DoWhile {
        body: Id,
        cond: Id,
    },
    For {
        init: Vec<Id>,
        cond: Option<Id>,
        update: Vec<Id>,
        body: Id,
    },
    ForEach {
        var: Id,
        expr: Id,
        body: Id,
    },
    Break {
        label: Option<String>,
    },
    Continue {
        label: Option<String>,
    },
    Return {
        expr: Option<Id>,
    },
    Throw {
        expr: Id,
    },
    Try {
        resources: Vec<Id>,
        block: Id,
        catches: Vec<Id>,
        finally: Option<Id>,
    },
    Catch {
        param: Id,
        block: Id,
    },
    Synchronized {
        lock: Id,
        block: Id,
    },
    Yield {
        value: Id,
    },
    Ident {
        name: String,
    },
    Select {
        expr: Id,
        name: String,
    },
    Literal {
        lit: LitKind,
    },
    Parens {
        expr: Id,
    },
    Assign {
        lhs: Id,
        rhs: Id,
    },
    CompoundAssign {
        op: &'static str,
        lhs: Id,
        rhs: Id,
    },
    Unary {
        op: UnaryOp,
        expr: Id,
    },
    Binary {
        op: &'static str,
        lhs: Id,
        rhs: Id,
    },
    Conditional {
        cond: Id,
        t: Id,
        f: Id,
    },
    InstanceOf {
        expr: Id,
        pattern: Id,
    },
    TypeCast {
        ty: Id,
        expr: Id,
    },
    Lambda {
        params: Vec<Id>,
        body: Id,
    },
    MemberRef {
        expr: Id,
        name: String,
        is_new: bool,
        targs: Vec<Id>,
    },
    MethodCall {
        targs: Vec<Id>,
        select: Id,
        args: Vec<Id>,
    },
    NewClass {
        encl: Option<Id>,
        targs: Vec<Id>,
        clazz: Id,
        args: Vec<Id>,
        body: Option<Id>,
    },
    NewArray {
        elem: Option<Id>,
        dims: Vec<Id>,
        inits: Option<Vec<Id>>,
        dim_annos: Vec<Vec<Id>>,
    },
    ArrayAccess {
        expr: Id,
        index: Id,
    },
    PrimitiveType {
        name: String,
    },
    ArrayType {
        elem: Id,
    },
    ParameterizedType {
        base: Id,
        args: Vec<Id>,
    },
    Wildcard {
        kind: WildKind,
        bound: Option<Id>,
    },
    UnionType {
        alts: Vec<Id>,
    },
    IntersectionType {
        bounds: Vec<Id>,
    },
    AnnotatedType {
        annos: Vec<Id>,
        underlying: Id,
    },
    Annotation {
        ty: Id,
        args: Vec<Id>,
    },
    BindingPattern {
        var: Id,
    },
    RecordPattern {
        deconstructor: Id,
        nested: Vec<Id>,
    },
    AnyPattern,
    ConstantLabel {
        expr: Id,
    },
    PatternLabel {
        pattern: Id,
    },
    DefaultLabel,
    Module {
        annos: Vec<Id>,
        open: bool,
        name: Id,
        directives: Vec<Id>,
    },
    Exports {
        pkg: Id,
        modules: Option<Vec<Id>>,
    },
    Opens {
        pkg: Id,
        modules: Option<Vec<Id>>,
    },
    Provides {
        service: Id,
        impls: Vec<Id>,
    },
    Requires {
        name: Id,
    },
    Uses {
        name: Id,
    },
}

pub struct Ast {
    pub nodes: Vec<Node>,
    pub root: Id,
    /// Positions of javadoc comments attached to declarations (javac's doc comment table).
    pub doc_comments: Vec<(Id, usize)>,
}

impl Ast {
    pub fn kind(&self, id: Id) -> &Kind {
        &self.nodes[id].kind
    }
    pub fn start(&self, id: Id) -> usize {
        self.nodes[id].start
    }
    pub fn end(&self, id: Id) -> usize {
        self.nodes[id].end
    }

    /// Whether the node is an expression (javac `ExpressionTree`).
    pub fn is_expression(&self, id: Id) -> bool {
        matches!(
            self.kind(id),
            Kind::Ident { .. }
                | Kind::Select { .. }
                | Kind::Literal { .. }
                | Kind::Parens { .. }
                | Kind::Assign { .. }
                | Kind::CompoundAssign { .. }
                | Kind::Unary { .. }
                | Kind::Binary { .. }
                | Kind::Conditional { .. }
                | Kind::InstanceOf { .. }
                | Kind::TypeCast { .. }
                | Kind::Lambda { .. }
                | Kind::MemberRef { .. }
                | Kind::MethodCall { .. }
                | Kind::NewClass { .. }
                | Kind::NewArray { .. }
                | Kind::ArrayAccess { .. }
                | Kind::SwitchExpr { .. }
                | Kind::AnnotatedType { .. }
                | Kind::Annotation { .. }
        )
    }

    pub fn class(&self, id: Id) -> &ClassDecl {
        match self.kind(id) {
            Kind::Class(c) => c,
            k => panic!("not a class: {k:?}"),
        }
    }
    pub fn var(&self, id: Id) -> &VarDecl {
        match self.kind(id) {
            Kind::Variable(v) => v,
            k => panic!("not a variable: {k:?}"),
        }
    }
    pub fn method(&self, id: Id) -> &MethodDecl {
        match self.kind(id) {
            Kind::Method(m) => m,
            k => panic!("not a method: {k:?}"),
        }
    }
    pub fn mods(&self, id: Id) -> (u32, &[Id]) {
        match self.kind(id) {
            Kind::Modifiers { flags, annotations } => (*flags, annotations),
            k => panic!("not modifiers: {k:?}"),
        }
    }
    pub fn is_variable(&self, id: Id) -> bool {
        matches!(self.kind(id), Kind::Variable(_))
    }

    /// Children in javac's TreeScanner order (used by generic scans).
    pub fn children(&self, id: Id) -> Vec<Id> {
        let mut v = Vec::new();
        let o = |v: &mut Vec<Id>, x: &Option<Id>| {
            if let Some(x) = x {
                v.push(*x)
            }
        };
        match self.kind(id) {
            Kind::CompilationUnit {
                pkg,
                imports,
                decls,
                module,
            } => {
                o(&mut v, pkg);
                v.extend(imports);
                v.extend(decls);
                o(&mut v, module);
            }
            Kind::Package { annotations, name } => {
                v.extend(annotations);
                v.push(*name);
            }
            Kind::Import { name, .. } => v.push(*name),
            Kind::Class(c) => {
                v.push(c.mods);
                v.extend(&c.tparams);
                o(&mut v, &c.extends);
                v.extend(&c.implements);
                v.extend(&c.permits);
                v.extend(&c.components);
                v.extend(&c.members);
            }
            Kind::Method(m) => {
                v.push(m.mods);
                o(&mut v, &m.ret);
                v.extend(&m.tparams);
                o(&mut v, &m.receiver);
                v.extend(&m.params);
                v.extend(&m.throws);
                o(&mut v, &m.default);
                o(&mut v, &m.body);
            }
            Kind::Variable(var) => {
                v.push(var.mods);
                o(&mut v, &var.ty);
                o(&mut v, &var.name_expr);
                o(&mut v, &var.init);
            }
            Kind::Modifiers { annotations, .. } => v.extend(annotations),
            Kind::TypeParameter {
                annotations,
                bounds,
                ..
            } => {
                v.extend(annotations);
                v.extend(bounds);
            }
            Kind::Block { stmts, .. } => v.extend(stmts),
            Kind::Empty | Kind::Break { .. } | Kind::Continue { .. } => {}
            Kind::Labeled { body, .. } => v.push(*body),
            Kind::ExprStmt { expr } => v.push(*expr),
            Kind::If { cond, then, els } => {
                v.push(*cond);
                v.push(*then);
                o(&mut v, els);
            }
            Kind::Assert { cond, detail } => {
                v.push(*cond);
                o(&mut v, detail);
            }
            Kind::Switch { selector, cases } | Kind::SwitchExpr { selector, cases } => {
                v.push(*selector);
                v.extend(cases);
            }
            Kind::Case {
                labels,
                guard,
                stmts,
                body,
                rule,
            } => {
                v.extend(labels);
                o(&mut v, guard);
                if *rule {
                    o(&mut v, body);
                } else {
                    v.extend(stmts);
                }
            }
            Kind::While { cond, body } => {
                v.push(*cond);
                v.push(*body);
            }
            Kind::DoWhile { body, cond } => {
                v.push(*body);
                v.push(*cond);
            }
            Kind::For {
                init,
                cond,
                update,
                body,
            } => {
                v.extend(init);
                o(&mut v, cond);
                v.extend(update);
                v.push(*body);
            }
            Kind::ForEach { var, expr, body } => {
                v.push(*var);
                v.push(*expr);
                v.push(*body);
            }
            Kind::Return { expr } => o(&mut v, expr),
            Kind::Throw { expr } => v.push(*expr),
            Kind::Try {
                resources,
                block,
                catches,
                finally,
            } => {
                v.extend(resources);
                v.push(*block);
                v.extend(catches);
                o(&mut v, finally);
            }
            Kind::Catch { param, block } => {
                v.push(*param);
                v.push(*block);
            }
            Kind::Synchronized { lock, block } => {
                v.push(*lock);
                v.push(*block);
            }
            Kind::Yield { value } => v.push(*value),
            Kind::Ident { .. } | Kind::Literal { .. } | Kind::PrimitiveType { .. } => {}
            Kind::Select { expr, .. } => v.push(*expr),
            Kind::Parens { expr } => v.push(*expr),
            Kind::Assign { lhs, rhs }
            | Kind::CompoundAssign { lhs, rhs, .. }
            | Kind::Binary { lhs, rhs, .. } => {
                v.push(*lhs);
                v.push(*rhs);
            }
            Kind::Unary { expr, .. } => v.push(*expr),
            Kind::Conditional { cond, t, f } => {
                v.push(*cond);
                v.push(*t);
                v.push(*f);
            }
            Kind::InstanceOf { expr, pattern } => {
                v.push(*expr);
                v.push(*pattern);
            }
            Kind::TypeCast { ty, expr } => {
                v.push(*ty);
                v.push(*expr);
            }
            Kind::Lambda { params, body } => {
                v.extend(params);
                v.push(*body);
            }
            Kind::MemberRef { expr, targs, .. } => {
                v.push(*expr);
                v.extend(targs);
            }
            Kind::MethodCall {
                targs,
                select,
                args,
            } => {
                v.extend(targs);
                v.push(*select);
                v.extend(args);
            }
            Kind::NewClass {
                encl,
                targs,
                clazz,
                args,
                body,
            } => {
                o(&mut v, encl);
                v.extend(targs);
                v.push(*clazz);
                v.extend(args);
                o(&mut v, body);
            }
            Kind::NewArray {
                elem,
                dims,
                inits,
                dim_annos,
            } => {
                o(&mut v, elem);
                v.extend(dims);
                if let Some(i) = inits {
                    v.extend(i);
                }
                for d in dim_annos {
                    v.extend(d);
                }
            }
            Kind::ArrayAccess { expr, index } => {
                v.push(*expr);
                v.push(*index);
            }
            Kind::ArrayType { elem } => v.push(*elem),
            Kind::ParameterizedType { base, args } => {
                v.push(*base);
                v.extend(args);
            }
            Kind::Wildcard { bound, .. } => o(&mut v, bound),
            Kind::UnionType { alts } => v.extend(alts),
            Kind::IntersectionType { bounds } => v.extend(bounds),
            Kind::AnnotatedType { annos, underlying } => {
                v.extend(annos);
                v.push(*underlying);
            }
            Kind::Annotation { ty, args } => {
                v.push(*ty);
                v.extend(args);
            }
            Kind::BindingPattern { var } => v.push(*var),
            Kind::RecordPattern {
                deconstructor,
                nested,
            } => {
                v.push(*deconstructor);
                v.extend(nested);
            }
            Kind::AnyPattern | Kind::DefaultLabel => {}
            Kind::ConstantLabel { expr } => v.push(*expr),
            Kind::PatternLabel { pattern } => v.push(*pattern),
            Kind::Module {
                annos,
                name,
                directives,
                ..
            } => {
                v.extend(annos);
                v.push(*name);
                v.extend(directives);
            }
            Kind::Exports { pkg, modules } | Kind::Opens { pkg, modules } => {
                v.push(*pkg);
                if let Some(m) = modules {
                    v.extend(m);
                }
            }
            Kind::Provides { service, impls } => {
                v.push(*service);
                v.extend(impls);
            }
            Kind::Requires { name } | Kind::Uses { name } => v.push(*name),
        }
        v
    }
}
