//! Declaration-level C/C++ parser. It is deliberately forgiving: it never
//! fails, keeps going after errors and records scopes, declarations and their
//! textual types for the index and the type evaluator.
use crate::fast::{HashMap, HashSet};
use crate::lex::{self, K, Tok};
use crate::pp::{self, Env, Pre};
use crate::text::Lines;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Namespace,
    Class,
    Struct,
    Union,
    Enum,
    Enumerator,
    Function,
    Method,
    Constructor,
    Destructor,
    Field,
    Variable,
    Parameter,
    Local,
    Typedef,
    Alias,
    Using,
    NamespaceAlias,
    Macro,
    TemplateParam,
    Concept,
}

impl Kind {
    pub fn is_type(self) -> bool {
        matches!(
            self,
            Kind::Class
                | Kind::Struct
                | Kind::Union
                | Kind::Enum
                | Kind::Typedef
                | Kind::Alias
                | Kind::TemplateParam
                | Kind::Concept
        )
    }
    pub fn is_record(self) -> bool {
        matches!(self, Kind::Class | Kind::Struct | Kind::Union)
    }
    pub fn is_function(self) -> bool {
        matches!(
            self,
            Kind::Function | Kind::Method | Kind::Constructor | Kind::Destructor
        )
    }
    pub fn is_value(self) -> bool {
        matches!(
            self,
            Kind::Field | Kind::Variable | Kind::Parameter | Kind::Local | Kind::Enumerator
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Namespace => "namespace",
            Kind::Class => "class",
            Kind::Struct => "struct",
            Kind::Union => "union",
            Kind::Enum => "enum",
            Kind::Enumerator => "enumerator",
            Kind::Function => "function",
            Kind::Method => "method",
            Kind::Constructor => "constructor",
            Kind::Destructor => "destructor",
            Kind::Field => "field",
            Kind::Variable => "variable",
            Kind::Parameter => "parameter",
            Kind::Local => "local variable",
            Kind::Typedef => "typedef",
            Kind::Alias => "type alias",
            Kind::Using => "using declaration",
            Kind::NamespaceAlias => "namespace alias",
            Kind::Macro => "macro",
            Kind::TemplateParam => "template parameter",
            Kind::Concept => "concept",
        }
    }
}

pub mod flag {
    pub const DEF: u32 = 1;
    pub const STATIC: u32 = 1 << 1;
    pub const CONST: u32 = 1 << 2;
    pub const VIRTUAL: u32 = 1 << 3;
    pub const PURE: u32 = 1 << 4;
    pub const OVERRIDE: u32 = 1 << 5;
    pub const INLINE: u32 = 1 << 6;
    pub const EXTERN: u32 = 1 << 7;
    pub const TEMPLATE: u32 = 1 << 8;
    pub const FRIEND: u32 = 1 << 9;
    pub const SCOPED: u32 = 1 << 10;
    pub const FORWARD: u32 = 1 << 11;
    pub const DELETED: u32 = 1 << 12;
    pub const DEFAULTED: u32 = 1 << 13;
    pub const CONSTEXPR: u32 = 1 << 14;
    pub const VARIADIC: u32 = 1 << 15;
    pub const EXPLICIT: u32 = 1 << 16;
    pub const DEPRECATED: u32 = 1 << 17;
    pub const RANGE_FOR: u32 = 1 << 18;
    pub const BINDING: u32 = 1 << 19;
    pub const MACRO_FN: u32 = 1 << 20;
    pub const CONST_METHOD: u32 = 1 << 21;
    pub const FNPTR: u32 = 1 << 22;
    pub const ANON: u32 = 1 << 23;
    pub const OPEN: u32 = 1 << 24;
    pub const INLINE_NS: u32 = 1 << 25;
    pub const FINAL: u32 = 1 << 26;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Access {
    Public,
    Protected,
    Private,
}

#[derive(Clone, Debug)]
pub struct Decl {
    pub name: (u32, u32),
    pub kind: Kind,
    pub scope: u32,
    pub extent: (u32, u32),
    /// Declared type, return type, aliased type, enum base or class bases.
    pub ty: Box<str>,
    /// Parameter list text including parentheses for functions.
    pub sig: Box<str>,
    /// Trailing function qualifiers such as `const noexcept override`.
    pub quals: Box<str>,
    /// Qualifier of an out-of-line definition (`Foo` in `Foo::bar`) or the
    /// enum name of an enumerator.
    pub qual: Box<str>,
    /// Template parameter list text without the angle brackets.
    pub tparams: Box<str>,
    /// Initializer span: `= expr`, `{...}`, range-for expression or value.
    pub init: (u32, u32),
    /// Body scope or u32::MAX.
    pub body: u32,
    pub flags: u32,
    pub access: Access,
    /// Structured binding index or parameter position.
    pub aux: u32,
}

impl Decl {
    pub fn has(&self, f: u32) -> bool {
        self.flags & f != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SK {
    File,
    Namespace,
    Class,
    Enum,
    Function,
    Block,
    Lambda,
    Template,
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub kind: SK,
    pub parent: u32,
    pub start: u32,
    pub end: u32,
    pub owner: u32,
    pub decls: Vec<u32>,
    pub usings: Vec<Box<str>>,
    pub name: Box<str>,
    /// Unscoped enums and anonymous/inline namespaces share their names.
    pub transparent: bool,
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub start: u32,
    pub end: u32,
    pub msg: String,
    /// 1 error, 2 warning, 3 information, 4 hint.
    pub severity: u8,
    pub code: &'static str,
}

pub struct Doc {
    pub text: String,
    pub lines: Lines,
    pub cpp: bool,
    pub full: bool,
    /// Structural code tokens: inactive and discarded branches removed.
    pub toks: Vec<Tok>,
    /// Matching bracket for each structural token, or u32::MAX.
    pub pair: Vec<u32>,
    pub pp: Vec<Tok>,
    pub directives: Vec<lex::Directive>,
    pub comments: Vec<(u32, u32)>,
    pub pre: Pre,
    pub decls: Vec<Decl>,
    pub scopes: Vec<Scope>,
    pub diags: Vec<Diag>,
    pub macro_names: Vec<Box<str>>,
    /// Declarations sorted by name offset: `(offset, index)`.
    pub by_off: Vec<(u32, u32)>,
    /// Sorted hashes of every identifier used in the file.
    pub idents: Vec<u32>,
    /// Scopes sorted by start offset: `(start, index)`.
    pub scope_order: Vec<(u32, u32)>,
    /// `(scope, name hash, declaration)` of large scopes, sorted; built by
    /// the first lookup that needs it.
    pub scope_names: std::cell::OnceCell<Vec<(u32, u32, u32)>>,
}

/// Scopes with more declarations than this are searched through
/// `Doc::scope_names` instead of one by one.
const INDEXED_SCOPE: usize = 16;

/// Declarations of one name in one scope, in declaration order.
pub enum Named<'a> {
    Scan(&'a Doc, &'a str, std::slice::Iter<'a, u32>),
    Indexed(&'a Doc, &'a str, std::slice::Iter<'a, (u32, u32, u32)>),
}

impl Iterator for Named<'_> {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        match self {
            Named::Scan(doc, name, it) => it
                .find(|&&di| doc.name(&doc.decls[di as usize]) == *name)
                .copied(),
            Named::Indexed(doc, name, it) => it
                .find(|e| doc.name(&doc.decls[e.2 as usize]) == *name)
                .map(|e| e.2),
        }
    }
}

pub const NONE: u32 = u32::MAX;

fn is_c_keyword(s: &str) -> bool {
    matches!(
        s,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "_Alignas"
            | "_Alignof"
            | "_Atomic"
            | "_Bool"
            | "_Complex"
            | "_Generic"
            | "_Imaginary"
            | "_Noreturn"
            | "_Static_assert"
            | "_Thread_local"
            | "asm"
            | "__asm__"
            | "__asm"
            | "typeof"
            | "__typeof__"
            | "__attribute__"
            | "__declspec"
            | "__extension__"
            | "__inline"
            | "__inline__"
            | "__forceinline"
            | "__restrict"
            | "__restrict__"
            | "__volatile__"
            | "__const"
            | "static_assert"
    )
}

fn is_cpp_only(s: &str) -> bool {
    matches!(
        s,
        "alignas"
            | "alignof"
            | "and"
            | "and_eq"
            | "bitand"
            | "bitor"
            | "bool"
            | "catch"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "class"
            | "compl"
            | "concept"
            | "consteval"
            | "constexpr"
            | "constinit"
            | "const_cast"
            | "co_await"
            | "co_return"
            | "co_yield"
            | "decltype"
            | "delete"
            | "dynamic_cast"
            | "explicit"
            | "export"
            | "false"
            | "friend"
            | "mutable"
            | "namespace"
            | "new"
            | "noexcept"
            | "not"
            | "not_eq"
            | "nullptr"
            | "operator"
            | "or"
            | "or_eq"
            | "private"
            | "protected"
            | "public"
            | "reinterpret_cast"
            | "requires"
            | "static_cast"
            | "template"
            | "this"
            | "thread_local"
            | "throw"
            | "true"
            | "try"
            | "typeid"
            | "typename"
            | "using"
            | "virtual"
            | "wchar_t"
            | "xor"
            | "xor_eq"
    )
}

pub fn is_keyword(s: &str, cpp: bool) -> bool {
    // `reinterpret_cast` is the longest, and none has a capital first letter.
    (2..=16).contains(&s.len())
        && !s.as_bytes()[0].is_ascii_uppercase()
        && (is_c_keyword(s) || (cpp && is_cpp_only(s)))
}

pub fn is_type_keyword(s: &str) -> bool {
    matches!(
        s,
        "void"
            | "bool"
            | "char"
            | "wchar_t"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "signed"
            | "unsigned"
            | "auto"
            | "_Bool"
            | "_Complex"
            | "__int8"
            | "__int16"
            | "__int32"
            | "__int64"
            | "__int128"
            | "__signed__"
            | "__unsigned__"
    )
}

fn is_storage(s: &str) -> bool {
    matches!(
        s,
        "static"
            | "extern"
            | "inline"
            | "virtual"
            | "explicit"
            | "constexpr"
            | "consteval"
            | "constinit"
            | "mutable"
            | "register"
            | "thread_local"
            | "_Thread_local"
            | "__thread"
            | "friend"
            | "__inline"
            | "__inline__"
            | "__forceinline"
            | "_Noreturn"
            | "__extension__"
            | "export"
            | "typename"
    )
}

fn is_cv(s: &str) -> bool {
    matches!(
        s,
        "const"
            | "volatile"
            | "restrict"
            | "__restrict"
            | "__restrict__"
            | "__const"
            | "__volatile__"
            | "_Atomic"
    )
}

fn is_callconv(s: &str) -> bool {
    matches!(
        s,
        "__cdecl"
            | "__stdcall"
            | "__fastcall"
            | "__thiscall"
            | "__vectorcall"
            | "__clrcall"
            | "_cdecl"
            | "_stdcall"
            | "__ptr64"
            | "__ptr32"
            | "__unaligned"
            | "__w64"
            | "__based"
    )
}

fn is_attr_fn(s: &str) -> bool {
    matches!(
        s,
        "__attribute__"
            | "__attribute"
            | "__declspec"
            | "alignas"
            | "_Alignas"
            | "__asm__"
            | "__asm"
            | "asm"
            | "_Pragma"
            | "__pragma"
    )
}

/// Identifier written like a macro: upper case, digits and underscores.
pub fn macro_like(s: &str) -> bool {
    s.len() > 1
        && s.bytes().any(|b| b.is_ascii_uppercase())
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

struct Spec {
    flags: u32,
    ty: Vec<Tok>,
    has_type: bool,
    record: Option<u32>,
    start: usize,
    /// Text of a named class-key used in the type, e.g. `struct foo`.
    deprecated: bool,
}

struct Declarator {
    name: Option<(usize, usize)>,
    qual: String,
    ptr: String,
    params: Option<(usize, usize)>,
    array: String,
    fnptr: bool,
    dtor: bool,
    operator: bool,
}

struct P<'a> {
    src: &'a str,
    t: &'a [Tok],
    pair: &'a [u32],
    i: usize,
    cpp: bool,
    full: bool,
    decls: Vec<Decl>,
    scopes: Vec<Scope>,
    diags: Vec<Diag>,
    quiet: &'a HashSet<&'a str>,
    fn_macros: &'a HashSet<&'a str>,
    depth: u32,
    access: Vec<Access>,
}

const MAX_DEPTH: u32 = 160;

impl<'a> P<'a> {
    #[inline]
    fn at(&self, k: usize) -> &'a str {
        self.t.get(self.i + k).map_or("", |t| t.text(self.src))
    }
    #[inline]
    fn s(&self, i: usize) -> &'a str {
        self.t.get(i).map_or("", |t| t.text(self.src))
    }
    #[inline]
    fn kind(&self, i: usize) -> K {
        self.t.get(i).map_or(K::Other, |t| t.kind)
    }
    #[inline]
    fn eof(&self) -> bool {
        self.i >= self.t.len()
    }
    fn off(&self, i: usize) -> u32 {
        self.t.get(i).map_or(self.src.len() as u32, |t| t.start)
    }
    fn end_off(&self, i: usize) -> u32 {
        if i == 0 {
            return 0;
        }
        self.t.get(i - 1).map_or(self.src.len() as u32, |t| t.end)
    }
    fn is_ident(&self, i: usize) -> bool {
        self.kind(i) == K::Ident && !is_keyword(self.s(i), self.cpp)
    }
    /// Index after the bracket group that opens at `i`.
    fn after(&self, i: usize) -> usize {
        match self.pair.get(i) {
            Some(&p) if p != NONE && p as usize > i => p as usize + 1,
            _ => self.t.len(),
        }
    }
    fn newline_between(&self, a: usize, b: usize) -> bool {
        let (Some(x), Some(y)) = (self.t.get(a), self.t.get(b)) else {
            return true;
        };
        self.src[x.end as usize..y.start as usize].contains('\n')
    }

    fn scope(
        &mut self,
        kind: SK,
        parent: u32,
        start: u32,
        end: u32,
        owner: u32,
        name: &str,
    ) -> u32 {
        self.scopes.push(Scope {
            kind,
            parent,
            start,
            end,
            owner,
            decls: Vec::new(),
            usings: Vec::new(),
            name: name.into(),
            transparent: false,
        });
        (self.scopes.len() - 1) as u32
    }

    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, scope: u32, kind: Kind, name: usize, extent: (u32, u32), ty: String) -> u32 {
        let tok = self.t[name];
        let access = self.access.last().copied().unwrap_or(Access::Public);
        self.decls.push(Decl {
            name: (tok.start, tok.end),
            kind,
            scope,
            extent,
            ty: ty.into(),
            sig: "".into(),
            quals: "".into(),
            qual: "".into(),
            tparams: "".into(),
            init: (0, 0),
            body: NONE,
            flags: 0,
            access,
            aux: 0,
        });
        let id = (self.decls.len() - 1) as u32;
        self.scopes[scope as usize].decls.push(id);
        id
    }

    fn skip_attrs(&mut self) -> bool {
        let mut any = false;
        loop {
            let s = self.at(0);
            if s == "[" && self.at(1) == "[" {
                let deprecated = self.src
                    [self.off(self.i) as usize..self.end_off(self.after(self.i)) as usize]
                    .contains("deprecated");
                self.i = self.after(self.i);
                any = true;
                if deprecated {
                    return true;
                }
            } else if is_attr_fn(s) && self.at(1) == "(" {
                self.i = self.after(self.i + 1);
                any = true;
            } else if is_callconv(s) {
                self.i += 1;
                any = true;
            } else {
                return any;
            }
        }
    }

    /// Skip a template argument list starting at `<`. Returns the index after
    /// the closing `>` when it looks like one.
    fn angles(&self, start: usize) -> Option<usize> {
        self.angles_in(start, false)
    }

    /// With `head`, logical operators are allowed (template heads and
    /// constraints) as they cannot be comparisons there.
    fn angles_in(&self, start: usize, head: bool) -> Option<usize> {
        if self.s(start) != "<" {
            return None;
        }
        let mut depth = 0i32;
        let mut i = start;
        let limit = (start + 4096).min(self.t.len());
        while i < limit {
            match self.s(i) {
                "<" => depth += 1,
                ">" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + 1);
                    }
                }
                "(" | "[" => {
                    i = self.after(i);
                    continue;
                }
                // `is_same<T, U>{}` value-initialisation inside arguments.
                "{" if matches!(
                    self.s(self.after(i)),
                    "," | ">" | "::" | ")" | "." | "&&" | "||"
                ) =>
                {
                    i = self.after(i);
                    continue;
                }
                "&&" | "||" if head => {}
                ";" | "{" | "}" | ")" | "]" | "&&" | "||" => return None,
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Parse `::? A<..>::B<..>::name` at `i`. Returns (end, last identifier).
    fn qname(&self, mut i: usize) -> Option<(usize, usize)> {
        if self.s(i) == "::" {
            i += 1;
        }
        let mut last = None;
        loop {
            if self.s(i) == "template" {
                i += 1;
            }
            if self.s(i) == "~" && self.kind(i + 1) == K::Ident {
                i += 1;
            }
            if self.kind(i) != K::Ident {
                return last.map(|l| (i, l));
            }
            if self.s(i) == "operator" {
                return Some((i, i));
            }
            last = Some(i);
            i += 1;
            if self.s(i) == "<"
                && let Some(end) = self.angles(i)
            {
                i = end;
            }
            if self.s(i) == "::"
                && (self.kind(i + 1) == K::Ident
                    || self.s(i + 1) == "~"
                    || self.s(i + 1) == "template")
            {
                i += 1;
                continue;
            }
            return last.map(|l| (i, l));
        }
    }

    /// Text of `a::b::` before the last component of a qualified name.
    fn qualifier(&self, from: usize, last: usize) -> String {
        let mut out = String::new();
        let mut i = from;
        while i < last {
            let s = self.s(i);
            if s == "<" {
                i = self.angles(i).unwrap_or(i + 1);
                continue;
            }
            if s == "template" || s == "~" {
                i += 1;
                continue;
            }
            out.push_str(s);
            i += 1;
        }
        out.trim_end_matches("::").to_string()
    }

    fn spell(&self, a: usize, b: usize) -> String {
        lex::spell(self.src, &self.t[a.min(self.t.len())..b.min(self.t.len())])
    }

    fn type_text(&self, toks: &[Tok]) -> String {
        lex::spell(self.src, toks)
    }

    // ── Declarations ───────────────────────────────────────────────────

    fn seq(&mut self, scope: u32, close: Option<usize>) {
        while !self.eof() {
            if let Some(c) = close
                && self.i >= c
            {
                return;
            }
            if self.at(0) == "}" {
                if close.is_none() {
                    // Stray brace at file level: skip it.
                    self.i += 1;
                    continue;
                }
                return;
            }
            let before = self.i;
            self.decl(scope, NONE, String::new());
            if self.i == before {
                self.i += 1;
            }
        }
    }

    fn decl(&mut self, scope: u32, tscope: u32, tparams: String) {
        let s = self.at(0);
        match s {
            ";" => {
                self.i += 1;
            }
            "namespace" if self.cpp => self.namespace(scope),
            "inline" if self.cpp && self.at(1) == "namespace" => {
                self.i += 1;
                self.namespace(scope);
                if let Some(last) = self
                    .scopes
                    .iter()
                    .rposition(|sc| sc.kind == SK::Namespace && sc.parent == scope)
                {
                    self.scopes[last].transparent = true;
                }
            }
            "template" if self.cpp => self.template(scope),
            "using" if self.cpp => self.using(scope, tscope, tparams),
            "typedef" => self.typedef(scope, tscope),
            "extern" if self.kind(self.i + 1) == K::Str => {
                if self.at(2) == "{" {
                    let open = self.i + 2;
                    let end = self.after(open);
                    self.i = open + 1;
                    self.seq(scope, Some(end - 1));
                    self.i = end;
                } else {
                    self.i += 2;
                }
            }
            "public" | "private" | "protected" if self.cpp && self.at(1) == ":" => {
                if let Some(a) = self.access.last_mut() {
                    *a = match s {
                        "public" => Access::Public,
                        "protected" => Access::Protected,
                        _ => Access::Private,
                    };
                }
                self.i += 2;
            }
            "public" | "private" | "protected" | "signals" | "slots" | "Q_SIGNALS" | "Q_SLOTS"
                if self.cpp
                    && (self.at(1) == "slots" || self.at(1) == "Q_SLOTS")
                    && self.at(2) == ":" =>
            {
                self.i += 3;
            }
            "signals" | "Q_SIGNALS" if self.at(1) == ":" => self.i += 2,
            "static_assert" | "_Static_assert" => {
                self.i = self.after(self.i + 1);
                if self.at(0) == ";" {
                    self.i += 1;
                }
            }
            "asm" | "__asm__" | "__asm" => self.skip_statement(),
            "export" if self.at(1) == "module" || self.at(1) == "import" => self.skip_statement(),
            "module" | "import"
                if self.cpp
                    && (self.kind(self.i + 1) == K::Ident
                        || self.at(1) == ";"
                        || self.kind(self.i + 1) == K::Str
                        || self.at(1) == "<") =>
            {
                self.skip_statement()
            }
            _ => self.simple(scope, tscope, tparams, 0),
        }
    }

    fn skip_statement(&mut self) {
        while !self.eof() {
            match self.at(0) {
                ";" => {
                    self.i += 1;
                    return;
                }
                "}" => return,
                "{" | "(" | "[" => self.i = self.after(self.i),
                _ => self.i += 1,
            }
        }
    }

    fn namespace(&mut self, scope: u32) {
        let kw = self.i;
        self.i += 1;
        self.skip_attrs();
        let mut names = Vec::new();
        while self.kind(self.i) == K::Ident {
            names.push(self.i);
            self.i += 1;
            if self.at(0) == "::" {
                self.i += 1;
                if self.at(0) == "inline" {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        self.skip_attrs();
        if self.at(0) == "=" {
            // namespace alias
            let target = self.i + 1;
            let mut end = target;
            while end < self.t.len() && self.s(end) != ";" {
                end += 1;
            }
            if let Some(&n) = names.last() {
                let id = self.add(
                    scope,
                    Kind::NamespaceAlias,
                    n,
                    (self.off(kw), self.end_off(end + 1)),
                    self.spell(target, end),
                );
                self.decls[id as usize].flags |= flag::DEF;
            }
            self.i = (end + 1).min(self.t.len());
            return;
        }
        if self.at(0) != "{" {
            self.skip_statement();
            return;
        }
        let open = self.i;
        let end = self.after(open);
        let mut parent = scope;
        let start = self.off(open);
        let stop = self.end_off(end);
        if names.is_empty() {
            let sc = self.scope(SK::Namespace, parent, start, stop, NONE, "");
            self.scopes[sc as usize].transparent = true;
            parent = sc;
        } else {
            for &n in &names {
                let id = self.add(
                    parent,
                    Kind::Namespace,
                    n,
                    (self.off(kw), stop),
                    String::new(),
                );
                self.decls[id as usize].flags |= flag::DEF;
                let name = self.s(n);
                let sc = self.scope(SK::Namespace, parent, start, stop, id, name);
                self.decls[id as usize].body = sc;
                parent = sc;
            }
        }
        self.i = open + 1;
        self.access.push(Access::Public);
        self.depth += 1;
        if self.depth < MAX_DEPTH {
            self.seq(parent, Some(end - 1));
        }
        self.depth -= 1;
        self.access.pop();
        self.i = end;
    }

    fn template(&mut self, scope: u32) {
        let kw = self.i;
        self.i += 1;
        if self.at(0) != "<" {
            // Explicit instantiation.
            self.skip_statement();
            return;
        }
        let open = self.i;
        let Some(close) = self.angles_in(open, true) else {
            self.skip_statement();
            return;
        };
        let text = self.spell(open + 1, close.saturating_sub(1));
        let ts = self.scope(SK::Template, scope, self.off(kw), self.off(kw), NONE, "");
        // Template parameters: names before `=`, `,` or `>` at depth 0.
        let mut i = open + 1;
        let mut chunk_start = i;
        let end = close.saturating_sub(1);
        while i <= end {
            let s = self.s(i);
            if s == "," || i == end {
                self.template_param(ts, chunk_start, i);
                chunk_start = i + 1;
            } else if s == "<" {
                if let Some(e) = self.angles_in(i, true) {
                    i = e;
                    continue;
                }
            } else if s == "(" || s == "[" || s == "{" {
                i = self.after(i);
                continue;
            }
            i += 1;
        }
        self.i = close;
        // `requires` clause after the template head.
        if self.at(0) == "requires" {
            self.requires();
        }
        if self.at(0) == "concept" && self.kind(self.i + 1) == K::Ident {
            let n = self.i + 1;
            let start = self.i;
            self.skip_statement();
            let id = self.add(
                scope,
                Kind::Concept,
                n,
                (self.off(kw), self.end_off(self.i)),
                String::new(),
            );
            let init = (self.t[start].start, self.end_off(self.i));
            let d = &mut self.decls[id as usize];
            d.flags |= flag::DEF | flag::TEMPLATE;
            d.tparams = text.clone().into();
            d.init = init;
            self.scopes[ts as usize].end = self.end_off(self.i);
            return;
        }
        let before = self.decls.len();
        match self.at(0) {
            "using" => self.using(scope, ts, text.clone()),
            "template" => self.template(scope),
            _ => self.simple(scope, ts, text.clone(), flag::TEMPLATE),
        }
        self.scopes[ts as usize].end = self.end_off(self.i);
        for d in &mut self.decls[before..] {
            if d.scope == scope && d.tparams.is_empty() {
                d.flags |= flag::TEMPLATE;
                d.tparams = text.clone().into();
            }
        }
    }

    fn requires(&mut self) {
        self.i += 1;
        // A constraint expression: primaries joined by && / ||.
        loop {
            match self.at(0) {
                "(" => self.i = self.after(self.i),
                "requires" => {
                    self.i += 1;
                    if self.at(0) == "(" {
                        self.i = self.after(self.i);
                    }
                    if self.at(0) == "{" {
                        self.i = self.after(self.i);
                    }
                }
                _ => {
                    if let Some((e, _)) = self.qname(self.i) {
                        self.i = e;
                        if self.at(0) == "(" {
                            self.i = self.after(self.i);
                        }
                    } else if self.at(0) == "!" || self.kind(self.i) == K::Number {
                        self.i += 1;
                        continue;
                    } else {
                        return;
                    }
                }
            }
            if self.at(0) == "&&" || self.at(0) == "||" {
                self.i += 1;
            } else {
                return;
            }
        }
    }

    fn template_param(&mut self, ts: u32, a: usize, b: usize) {
        if a >= b {
            return;
        }
        // Stop before a default argument.
        let mut end = a;
        while end < b && self.s(end) != "=" {
            if self.s(end) == "<" {
                end = self.angles_in(end, true).unwrap_or(end + 1);
                continue;
            }
            end += 1;
        }
        let mut name = None;
        for i in (a..end).rev() {
            if self.is_ident(i) {
                // A lone `class`/`typename` has no name.
                if i > a || !matches!(self.s(i), "class" | "typename") {
                    name = Some(i);
                }
                break;
            }
            if self.s(i) != "..." {
                break;
            }
        }
        let Some(n) = name else { return };
        let first = self.s(a);
        let type_param = matches!(first, "class" | "typename" | "template")
            // `Concept T`: a single non-keyword name before the parameter.
            || (n == a + 1 && self.is_ident(a) && first != "auto")
            || (n == a + 2 && self.is_ident(a) && self.s(a + 1) == "...");
        let ty = if type_param {
            String::new()
        } else {
            self.spell(a, n)
        };
        let kind = if type_param {
            Kind::TemplateParam
        } else {
            Kind::Parameter
        };
        let id = self.add(ts, kind, n, (self.off(a), self.end_off(b)), ty);
        let init = (self.off(end + 1), self.end_off(b));
        let d = &mut self.decls[id as usize];
        d.flags |= flag::DEF;
        if end < b {
            d.init = init;
        }
    }

    fn using(&mut self, scope: u32, tscope: u32, tparams: String) {
        let kw = self.i;
        self.i += 1;
        if self.at(0) == "namespace" {
            let a = self.i + 1;
            let mut e = a;
            while e < self.t.len() && self.s(e) != ";" {
                e += 1;
            }
            let name = self.spell(a, e);
            self.scopes[scope as usize].usings.push(name.into());
            self.i = (e + 1).min(self.t.len());
            return;
        }
        if self.at(0) == "enum" {
            self.skip_statement();
            return;
        }
        if self.at(0) == "typename" {
            self.i += 1;
        }
        // using Name [attrs] = type;
        if self.is_ident(self.i) && (self.at(1) == "=" || (self.at(1) == "[" && self.at(2) == "["))
        {
            let n = self.i;
            self.i += 1;
            self.skip_attrs();
            self.i += 1; // '='
            let a = self.i;
            self.skip_statement();
            let e = if self.s(self.i - 1) == ";" {
                self.i - 1
            } else {
                self.i
            };
            let ty = self.spell(a, e);
            let id = self.add(
                scope,
                Kind::Alias,
                n,
                (self.off(kw), self.end_off(self.i)),
                ty,
            );
            let d = &mut self.decls[id as usize];
            d.flags |= flag::DEF;
            if !tparams.is_empty() {
                d.flags |= flag::TEMPLATE;
                d.tparams = tparams.into();
            }
            let _ = tscope;
            return;
        }
        // using A::B::name;
        let a = self.i;
        let Some((e, last)) = self.qname(a) else {
            self.skip_statement();
            return;
        };
        let full = self.spell(a, e);
        self.i = e;
        self.skip_statement();
        if self.kind(last) == K::Ident {
            let id = self.add(
                scope,
                Kind::Using,
                last,
                (self.off(kw), self.end_off(self.i)),
                full,
            );
            self.decls[id as usize].flags |= flag::DEF;
        }
    }

    fn typedef(&mut self, scope: u32, tscope: u32) {
        let kw = self.i;
        self.i += 1;
        let spec = self.specifiers(scope, tscope, true);
        let base = self.type_text(&spec.ty);
        loop {
            let Some(d) = self.declarator(false) else {
                self.skip_statement();
                return;
            };
            if let Some((n, _)) = d.name {
                let mut ty = format!("{base}{}", d.ptr);
                if (d.fnptr || (d.params.is_some()))
                    && let Some((pa, pb)) = d.params
                {
                    ty = format!("{base}({}){}", d.ptr.trim(), self.spell(pa, pb));
                }
                ty.push_str(&d.array);
                // Name an anonymous record after its typedef.
                if let Some(r) = spec.record
                    && self.decls[r as usize].has(flag::ANON)
                    && d.ptr.is_empty()
                    && d.array.is_empty()
                    && !d.fnptr
                {
                    let tok = self.t[n];
                    let rd = &mut self.decls[r as usize];
                    rd.name = (tok.start, tok.end);
                    rd.flags &= !flag::ANON;
                    let body = rd.body;
                    if body != NONE {
                        self.scopes[body as usize].name = tok.text(self.src).into();
                    }
                } else {
                    let id = self.add(
                        scope,
                        Kind::Typedef,
                        n,
                        (self.off(kw), self.off(self.i)),
                        ty,
                    );
                    let dd = &mut self.decls[id as usize];
                    dd.flags |= flag::DEF;
                    if d.fnptr {
                        dd.flags |= flag::FNPTR;
                    }
                }
            }
            self.skip_init();
            match self.at(0) {
                "," => self.i += 1,
                ";" => {
                    self.i += 1;
                    break;
                }
                _ => {
                    self.skip_statement();
                    break;
                }
            }
        }
        let end = self.end_off(self.i);
        for d in self.decls.iter_mut().rev() {
            if d.extent.0 < self.t[kw].start {
                break;
            }
            if d.kind == Kind::Typedef && d.scope == scope {
                d.extent.1 = end;
            }
        }
    }

    /// Parse declaration specifiers. Stops before the declarator.
    fn specifiers(&mut self, scope: u32, tscope: u32, in_typedef: bool) -> Spec {
        let mut spec = Spec {
            flags: 0,
            ty: Vec::new(),
            has_type: false,
            record: None,
            start: self.i,
            deprecated: false,
        };
        let _ = in_typedef;
        loop {
            if self.eof() {
                break;
            }
            let i = self.i;
            let s = self.at(0);
            if (s == "[" && self.at(1) == "[") || is_attr_fn(s) || is_callconv(s) {
                if s == "[" {
                    let txt = &self.src[self.off(i) as usize..self.end_off(self.after(i)) as usize];
                    if txt.contains("deprecated") {
                        spec.deprecated = true;
                    }
                }
                if s == "__declspec"
                    && self.src[self.off(i) as usize..self.end_off(self.after(i + 1)) as usize]
                        .contains("deprecated")
                {
                    spec.deprecated = true;
                }
                self.skip_attrs();
                if self.i == i {
                    self.i += 1;
                }
                continue;
            }
            if self.kind(i) != K::Ident && s != "::" {
                break;
            }
            if is_storage(s) {
                spec.flags |= match s {
                    "static" => flag::STATIC,
                    "extern" => flag::EXTERN,
                    "inline" | "__inline" | "__inline__" | "__forceinline" => flag::INLINE,
                    "virtual" => flag::VIRTUAL,
                    "constexpr" | "consteval" | "constinit" => flag::CONSTEXPR,
                    "friend" => flag::FRIEND,
                    "explicit" => flag::EXPLICIT,
                    _ => 0,
                };
                self.i += 1;
                if s == "explicit" && self.at(0) == "(" {
                    self.i = self.after(self.i);
                }
                if s == "typename" {
                    // `typename T::type` is a type name.
                    if let Some((e, _)) = self.qname(self.i) {
                        spec.ty.extend_from_slice(&self.t[self.i..e]);
                        spec.has_type = true;
                        self.i = e;
                    }
                }
                continue;
            }
            if is_cv(s) {
                if s == "const" {
                    spec.flags |= flag::CONST;
                }
                if s == "_Atomic" && self.at(1) == "(" {
                    let e = self.after(i + 1);
                    spec.ty.extend_from_slice(&self.t[i + 2..e - 1]);
                    spec.has_type = true;
                    self.i = e;
                    continue;
                }
                spec.ty.push(self.t[i]);
                self.i += 1;
                continue;
            }
            if is_type_keyword(s) {
                // `long long`, `unsigned int` etc. keep accumulating.
                spec.ty.push(self.t[i]);
                spec.has_type = true;
                self.i += 1;
                continue;
            }
            if matches!(
                s,
                "decltype" | "typeof" | "__typeof__" | "__typeof" | "__underlying_type"
            ) && self.at(1) == "("
            {
                let e = self.after(i + 1);
                spec.ty.extend_from_slice(&self.t[i..e]);
                spec.has_type = true;
                self.i = e;
                continue;
            }
            if matches!(s, "class" | "struct" | "union") && (self.cpp || s != "class") {
                if spec.has_type {
                    break;
                }
                self.record(scope, tscope, &mut spec);
                continue;
            }
            if s == "enum" {
                if spec.has_type {
                    break;
                }
                self.enumeration(scope, &mut spec);
                continue;
            }
            if is_keyword(s, self.cpp) && s != "operator" {
                break;
            }
            if s == "operator" {
                break;
            }
            // A name.
            if spec.has_type {
                // An attribute macro between the type and the declarator:
                // `int EXPORT f();` or `struct Foo DLL bar;`.
                if self.quiet.contains(s) && self.is_ident(i + 1) {
                    self.i += 1;
                    continue;
                }
                if macro_like(s)
                    && self.is_ident(i + 1)
                    && self.at(1) != "operator"
                    && !matches!(self.at(2), "::" | "<")
                    && matches!(self.at(2), "(" | ";" | "=" | "[" | "," | "{")
                    && !self.fn_macros.contains(s)
                {
                    self.i += 1;
                    continue;
                }
                break;
            }
            if self.quiet.contains(s) && (self.is_ident(i + 1) || matches!(self.at(1), "::")) {
                self.i += 1;
                continue;
            }
            let Some((e, last)) = self.qname(i) else {
                break;
            };
            // `NAME(...)` attribute macro before the type: `DECLSPEC(x) int f();`
            if e == last + 1 && self.at(e - i) == "(" && self.fn_macros.contains(s) {
                let after = self.after(e);
                if self.is_ident(after)
                    || is_type_keyword(self.s(after))
                    || is_keyword(self.s(after), self.cpp)
                        && matches!(
                            self.s(after),
                            "const"
                                | "static"
                                | "struct"
                                | "class"
                                | "enum"
                                | "unsigned"
                                | "signed"
                        )
                {
                    self.i = after;
                    continue;
                }
            }
            // A constructor, destructor or a function without return type.
            if matches!(self.s(e), "(")
                || self.s(last) == "operator"
                || self.s(last.saturating_sub(1)) == "~"
            {
                // Decide below whether this is the declarator.
                if self.constructor_like(scope, i, e, last) {
                    break;
                }
            }
            // An ALL_CAPS macro before a real type: `EXPORT int f();`
            if macro_like(s) && e == i + 1 && !self.fn_macros.contains(s) {
                let n = self.s(e);
                if (self.is_ident(e)
                    && !matches!(self.s(e + 1), "(" | ";" | "=" | "[" | "," | ")" | ":" | "{"))
                    || is_type_keyword(n)
                    || is_cv(n)
                    || is_storage(n)
                    || matches!(n, "struct" | "class" | "union" | "enum")
                {
                    self.i += 1;
                    continue;
                }
            }
            spec.ty.extend_from_slice(&self.t[i..e]);
            spec.has_type = true;
            self.i = e;
        }
        spec
    }

    /// Is the qualified name at [i, e) the declarator of a constructor-like
    /// declaration (no type before it)?
    fn constructor_like(&self, scope: u32, i: usize, e: usize, last: usize) -> bool {
        let name = self.s(last);
        if self.s(last.saturating_sub(1)) == "~" || name == "operator" {
            return true;
        }
        if self.s(e) != "(" {
            return false;
        }
        let sc = &self.scopes[scope as usize];
        if sc.kind == SK::Class && *sc.name == *name && e == last + 1 && i == last {
            return true;
        }
        // Out-of-line `A::A(`.
        if last > i + 1 && self.s(last - 1) == "::" {
            let prev = (i..last - 1).rev().find(|&j| self.kind(j) == K::Ident);
            if prev.is_some_and(|p| self.s(p) == name) {
                return true;
            }
        }
        false
    }

    fn record(&mut self, scope: u32, tscope: u32, spec: &mut Spec) {
        let key = self.i;
        let kind = match self.at(0) {
            "class" => Kind::Class,
            "union" => Kind::Union,
            _ => Kind::Struct,
        };
        self.i += 1;
        let mut deprecated = self.skip_attrs();
        // Export macros: `class DLL_API Foo`.
        while (self.quiet.contains(self.at(0)) || macro_like(self.at(0)))
            && self.kind(self.i + 1) == K::Ident
            && self.at(1) != "final"
        {
            self.i += 1;
            if self.at(0) == "(" {
                self.i = self.after(self.i);
            }
            deprecated |= self.skip_attrs();
        }
        let named = self.qname(self.i);
        let mut name_tok = None;
        let mut qual = String::new();
        if let Some((e, last)) = named {
            if self.kind(last) == K::Ident {
                name_tok = Some(last);
                qual = self.qualifier(self.i, last);
            }
            spec.ty.extend_from_slice(&self.t[self.i..e]);
            self.i = e;
        }
        spec.has_type = true;
        self.skip_attrs();
        let mut final_ = false;
        if self.at(0) == "final" || self.at(0) == "sealed" {
            final_ = true;
            self.i += 1;
        }
        let mut bases = String::new();
        if self.at(0) == ":" && self.cpp {
            let a = self.i + 1;
            let mut j = a;
            while j < self.t.len() && self.s(j) != "{" && self.s(j) != ";" {
                if self.s(j) == "<" {
                    j = self.angles(j).unwrap_or(j + 1);
                    continue;
                }
                if self.s(j) == "(" {
                    j = self.after(j);
                    continue;
                }
                j += 1;
            }
            bases = self.spell(a, j);
            self.i = j;
        }
        if self.at(0) != "{" {
            // Elaborated type or forward declaration.
            if let Some(n) = name_tok
                && self.at(0) == ";"
                && spec.ty.len() == self.i - (key + 1)
                && self.s(key.saturating_sub(1)) != "friend"
            {
                let id = self.add(
                    scope,
                    kind,
                    n,
                    (self.off(key), self.end_off(self.i + 1)),
                    String::new(),
                );
                let d = &mut self.decls[id as usize];
                d.flags |= flag::FORWARD;
                d.qual = qual.into();
                spec.record = Some(id);
            }
            if spec
                .ty
                .first()
                .is_some_and(|t| t.start != self.t[key].start)
            {
                // keep the class key in the type for C (`struct foo *p`).
            }
            return;
        }
        let open = self.i;
        let end = self.after(open);
        let name_idx = name_tok.unwrap_or(key);
        let id = self.add(
            scope,
            kind,
            name_idx,
            (self.off(key), self.end_off(end)),
            bases,
        );
        let parent = if tscope != NONE { tscope } else { scope };
        let nm = name_tok.map_or("", |n| self.s(n));
        let body = self.scope(SK::Class, parent, self.off(open), self.end_off(end), id, nm);
        {
            let d = &mut self.decls[id as usize];
            d.flags |= flag::DEF;
            if name_tok.is_none() {
                d.flags |= flag::ANON;
            }
            if deprecated {
                d.flags |= flag::DEPRECATED;
            }
            if final_ {
                d.flags |= flag::FINAL;
            }
            d.body = body;
            d.qual = qual.into();
        }
        spec.record = Some(id);
        self.i = open + 1;
        self.access.push(if kind == Kind::Class {
            Access::Private
        } else {
            Access::Public
        });
        self.depth += 1;
        if self.depth < MAX_DEPTH {
            self.seq(body, Some(end - 1));
        }
        self.depth -= 1;
        self.access.pop();
        self.i = end;
        // An anonymous struct or union member exposes its fields.
        if name_tok.is_none() && self.at(0) == ";" {
            self.scopes[body as usize].transparent = true;
        }
        // `};` is required after a class body unless declarators follow.
        let next = self.at(0);
        let ok = next == ";"
            || self.is_ident(self.i)
            || matches!(
                next,
                "*" | "&"
                    | "&&"
                    | "("
                    | "["
                    | "const"
                    | "volatile"
                    | "alignas"
                    | "__attribute__"
                    | ","
                    | ")"
                    | "="
                    | ">"
                    | "{"
                    | "__declspec"
                    | "::"
            )
            || self.eof() && false;
        if !ok && self.full_class_check(scope) {
            let at = self.t[end - 1];
            self.diags.push(Diag {
                start: at.start,
                end: at.end,
                msg: format!("Expected ';' after {} definition", kind.label()),
                severity: 1,
                code: "missing-semicolon",
            });
        }
    }

    fn full_class_check(&self, scope: u32) -> bool {
        matches!(
            self.scopes[scope as usize].kind,
            SK::File | SK::Namespace | SK::Class
        )
    }

    fn enumeration(&mut self, scope: u32, spec: &mut Spec) {
        let key = self.i;
        self.i += 1;
        let mut scoped = false;
        if matches!(self.at(0), "class" | "struct") && self.cpp {
            scoped = true;
            self.i += 1;
        }
        let deprecated = self.skip_attrs();
        while macro_like(self.at(0)) && self.kind(self.i + 1) == K::Ident {
            self.i += 1;
        }
        let mut name_tok = None;
        let mut qual = String::new();
        if let Some((e, last)) = self.qname(self.i) {
            name_tok = Some(last);
            qual = self.qualifier(self.i, last);
            spec.ty.extend_from_slice(&self.t[self.i..e]);
            self.i = e;
        }
        spec.has_type = true;
        let mut base = String::new();
        if self.at(0) == ":" {
            let a = self.i + 1;
            let mut j = a;
            while j < self.t.len() && !matches!(self.s(j), "{" | ";") {
                j += 1;
            }
            base = self.spell(a, j);
            self.i = j;
        }
        if self.at(0) != "{" {
            if let Some(n) = name_tok
                && self.at(0) == ";"
            {
                let id = self.add(
                    scope,
                    Kind::Enum,
                    n,
                    (self.off(key), self.end_off(self.i + 1)),
                    base,
                );
                let d = &mut self.decls[id as usize];
                d.flags |= flag::FORWARD;
                if scoped {
                    d.flags |= flag::SCOPED;
                }
                spec.record = Some(id);
            }
            return;
        }
        let open = self.i;
        let end = self.after(open);
        let id = self.add(
            scope,
            Kind::Enum,
            name_tok.unwrap_or(key),
            (self.off(key), self.end_off(end)),
            base,
        );
        let nm = name_tok.map_or("", |n| self.s(n)).to_string();
        let body = self.scope(SK::Enum, scope, self.off(open), self.end_off(end), id, &nm);
        self.scopes[body as usize].transparent = !scoped;
        {
            let d = &mut self.decls[id as usize];
            d.flags |= flag::DEF;
            if scoped {
                d.flags |= flag::SCOPED;
            }
            if name_tok.is_none() {
                d.flags |= flag::ANON;
            }
            if deprecated {
                d.flags |= flag::DEPRECATED;
            }
            d.body = body;
            d.qual = qual.into();
        }
        spec.record = Some(id);
        let mut i = open + 1;
        let close = end - 1;
        let mut index = 0u32;
        while i < close {
            if self.is_ident(i) {
                let n = i;
                i += 1;
                // Attributes on enumerators.
                while i < close && (self.s(i) == "[" || is_attr_fn(self.s(i))) {
                    i = if self.s(i) == "[" {
                        self.after(i)
                    } else {
                        self.after(i + 1)
                    };
                }
                let mut init = (0, 0);
                if self.s(i) == "=" {
                    let a = i + 1;
                    let mut j = a;
                    while j < close && self.s(j) != "," {
                        if matches!(self.s(j), "(" | "[" | "{") {
                            j = self.after(j);
                            continue;
                        }
                        j += 1;
                    }
                    init = (self.off(a), self.end_off(j));
                    i = j;
                }
                let e = self.add(
                    body,
                    Kind::Enumerator,
                    n,
                    (self.off(n), self.end_off(i)),
                    nm.clone(),
                );
                let d = &mut self.decls[e as usize];
                d.flags |= flag::DEF | flag::CONST;
                d.init = init;
                d.qual = nm.clone().into();
                d.aux = index;
                index += 1;
            } else {
                // Skip unexpected tokens such as macros that generate items.
                if matches!(self.s(i), "(" | "[" | "{") {
                    i = self.after(i);
                    continue;
                }
            }
            if self.s(i) == "," {
                i += 1;
            } else if i < close && !self.is_ident(i) {
                i += 1;
            }
        }
        self.i = end;
    }

    /// Parse a declarator. With `abstract`, a missing name is fine.
    fn declarator(&mut self, abstract_: bool) -> Option<Declarator> {
        let mut d = Declarator {
            name: None,
            qual: String::new(),
            ptr: String::new(),
            params: None,
            array: String::new(),
            fnptr: false,
            dtor: false,
            operator: false,
        };
        let start = self.i;
        // Pointer operators.
        loop {
            self.skip_attrs();
            let s = self.at(0);
            match s {
                "*" | "&" | "&&" | "^" => {
                    d.ptr.push_str(s);
                    self.i += 1;
                }
                _ if is_cv(s) => {
                    if !d.ptr.is_empty() {
                        d.ptr.push(' ');
                        d.ptr.push_str(s);
                        d.ptr.push(' ');
                    }
                    self.i += 1;
                }
                _ if self.kind(self.i) == K::Ident && self.at(1) == "::" && {
                    // Member pointer `C::*`.
                    let mut j = self.i;
                    while self.kind(j) == K::Ident && self.s(j + 1) == "::" {
                        j += 2;
                    }
                    self.s(j) == "*"
                } =>
                {
                    while self.kind(self.i) == K::Ident && self.at(1) == "::" {
                        d.ptr.push_str(self.at(0));
                        d.ptr.push_str("::");
                        self.i += 2;
                    }
                }
                _ => break,
            }
        }
        d.ptr = d.ptr.trim().replace("  ", " ");
        self.skip_attrs();
        let s = self.at(0);
        if s == "(" {
            // Parenthesized declarator: `(*name)(...)`, `(&arr)[3]`, `(name)`.
            let close = self.after(self.i) - 1;
            let inner = self.s(self.i + 1);
            if matches!(inner, "*" | "&" | "&&" | "^")
                || is_callconv(inner)
                || (self.kind(self.i + 1) == K::Ident && self.s(self.i + 2) == "::")
                || (self.is_ident(self.i + 1) && self.s(self.i + 2) == ")" && !abstract_)
            {
                let save = self.i;
                self.i += 1;
                let inner_d = self.declarator(true);
                if self.i == close {
                    self.i = close + 1;
                    if let Some(inner_d) = inner_d {
                        d.name = inner_d.name;
                        d.qual = inner_d.qual;
                        let outer = std::mem::take(&mut d.ptr);
                        d.ptr = outer;
                        if self.at(0) == "(" {
                            let pe = self.after(self.i);
                            d.params = Some((self.i, pe));
                            self.i = pe;
                            d.fnptr = !inner_d.ptr.is_empty();
                            if d.fnptr {
                                d.ptr = format!("{}{}", d.ptr, "");
                                d.array = format!("({})", inner_d.ptr);
                            }
                            self.quals();
                        } else if !inner_d.ptr.is_empty() {
                            // Pointer to array.
                            while self.at(0) == "[" {
                                let e = self.after(self.i);
                                d.array.push_str(&self.spell(self.i, e));
                                self.i = e;
                            }
                            d.ptr.push_str(&inner_d.ptr);
                        } else if let Some(p) = inner_d.params {
                            d.params = Some(p);
                        }
                        return Some(d);
                    }
                }
                self.i = save;
                if !abstract_ {
                    return None;
                }
            }
            if abstract_ {
                // Abstract function type: `void(int)`.
                let pe = self.after(self.i);
                d.params = Some((self.i, pe));
                self.i = pe;
                return Some(d);
            }
            return None;
        }
        if s == "~" && self.kind(self.i + 1) == K::Ident {
            d.dtor = true;
            d.name = Some((self.i + 1, self.i + 2));
            self.i += 2;
        } else if s == "operator" {
            d.operator = true;
            let a = self.i;
            self.i += 1;
            // Operator name runs to the parameter list.
            if self.at(0) == "(" && self.at(1) == ")" {
                self.i += 2;
            } else if self.at(0) == "[" && self.at(1) == "]" {
                self.i += 2;
            } else {
                while !self.eof() && self.at(0) != "(" && self.at(0) != ";" {
                    if matches!(self.at(0), "new" | "delete") && self.at(1) == "[" {
                        self.i += 3;
                        continue;
                    }
                    if self.at(0) == "<"
                        && self.at(1) != "("
                        && self.at(1) != "<"
                        && self.at(1) != "="
                        && self.i > a + 1
                    {
                        match self.angles(self.i) {
                            Some(e) => self.i = e,
                            None => self.i += 1,
                        }
                        continue;
                    }
                    self.i += 1;
                }
            }
            d.name = Some((a, self.i));
        } else if self.kind(self.i) == K::Ident || s == "::" {
            let Some((e, last)) = self.qname(self.i) else {
                return None;
            };
            if is_keyword(self.s(last), self.cpp) && self.s(last) != "operator" {
                if abstract_ {
                    return Some(d);
                }
                return None;
            }
            d.qual = self.qualifier(self.i, last);
            if self.s(last) == "operator" {
                self.i = last;
                d.operator = true;
                let a = self.i;
                self.i += 1;
                if self.at(0) == "(" && self.at(1) == ")" {
                    self.i += 2;
                } else {
                    while !self.eof() && self.at(0) != "(" && self.at(0) != ";" {
                        self.i += 1;
                    }
                }
                d.name = Some((a, self.i));
            } else {
                d.dtor = self.s(last.saturating_sub(1)) == "~";
                d.name = Some((last, last + 1));
                self.i = e;
            }
        } else if !abstract_ {
            if self.i == start {
                return None;
            }
            return None;
        }
        self.skip_attrs();
        // Suffixes.
        loop {
            match self.at(0) {
                "(" if d.params.is_none() => {
                    let pe = self.after(self.i);
                    d.params = Some((self.i, pe));
                    self.i = pe;
                }
                "[" if self.at(1) != "[" => {
                    let e = self.after(self.i);
                    d.array.push_str(&self.spell(self.i, e));
                    self.i = e;
                }
                _ => break,
            }
        }
        Some(d)
    }

    /// Function qualifiers after a parameter list. Returns (text, flags).
    fn quals(&mut self) -> (String, u32) {
        let mut text = Vec::new();
        let mut flags = 0;
        loop {
            let s = self.at(0);
            match s {
                "const" => {
                    flags |= flag::CONST_METHOD;
                    text.push(s);
                    self.i += 1;
                }
                "volatile" | "&" | "&&" | "mutable" | "constexpr" => {
                    text.push(s);
                    self.i += 1;
                }
                "noexcept" | "throw" | "__attribute__" | "__declspec" | "alignas" | "__asm__"
                | "asm" | "__asm" => {
                    if s == "noexcept" || s == "throw" {
                        text.push(s);
                    }
                    self.i += 1;
                    if self.at(0) == "(" {
                        self.i = self.after(self.i);
                    }
                }
                "override" => {
                    flags |= flag::OVERRIDE;
                    text.push(s);
                    self.i += 1;
                }
                "final" | "sealed" => {
                    flags |= flag::OVERRIDE | flag::FINAL;
                    text.push(s);
                    self.i += 1;
                }
                "[" if self.at(1) == "[" => self.i = self.after(self.i),
                "requires" => self.requires(),
                _ if is_callconv(s) => self.i += 1,
                _ if self.quiet.contains(s) => self.i += 1,
                _ if macro_like(s)
                    && !matches!(self.at(1), "(" | "=")
                    && matches!(
                        self.at(1),
                        ";" | "{" | "=" | ":" | "override" | "const" | "->"
                    ) =>
                {
                    self.i += 1
                }
                _ => break,
            }
        }
        (text.join(" "), flags)
    }

    /// Does the parenthesized group look like a parameter list?
    fn looks_like_params(&self, a: usize, b: usize, block: bool) -> bool {
        let (open, close) = (a + 1, b - 1);
        if open >= close {
            return true;
        }
        let first = self.s(open);
        if is_type_keyword(first)
            || is_cv(first)
            || matches!(
                first,
                "struct" | "class" | "enum" | "union" | "typename" | "..." | "register"
            )
            || (first == "[" && self.s(open + 1) == "[")
        {
            return true;
        }
        match self.kind(open) {
            K::Number | K::Str | K::Char => return false,
            K::Punct => return first == "::" && !block,
            _ => {}
        }
        if is_keyword(first, self.cpp) {
            return false;
        }
        // `T name`, `T* name`, `T&`, `ns::T<int> x`.
        let Some((e, _)) = self.qname(open) else {
            return false;
        };
        let next = self.s(e);
        if e >= close || next == "," {
            // A single name: a type in a declaration context, a value in a block.
            return !block;
        }
        if self.is_ident(e) || is_cv(next) || next == "..." {
            return true;
        }
        if matches!(next, "*" | "&" | "&&") {
            let after = self.s(e + 1);
            return (self.is_ident(e + 1)
                || matches!(after, "," | ")" | "*" | "&" | "const" | "[" | "(" | "..."))
                && !(block && self.kind(e + 1) == K::Number);
        }
        if next == "(" && matches!(self.s(e + 1), "*" | "&" | "^") {
            return true;
        }
        if next == "[" && !block {
            return true;
        }
        false
    }

    fn simple(&mut self, scope: u32, tscope: u32, tparams: String, extra: u32) {
        let start = self.i;
        if self.depth >= MAX_DEPTH {
            self.skip_statement();
            return;
        }
        // A macro invocation on its own line, e.g. `Q_OBJECT` or `DECLARE(X)`.
        if self.kind(self.i) == K::Ident && !is_keyword(self.at(0), self.cpp) {
            let s = self.at(0);
            let mut j = self.i + 1;
            let call = self.at(1) == "(";
            if call {
                j = self.after(self.i + 1);
            }
            let macroish = macro_like(s) || self.fn_macros.contains(s) || self.quiet.contains(s);
            if macroish
                && j < self.t.len()
                && self.newline_between(j - 1, j)
                && !matches!(
                    self.s(j),
                    ";" | "{"
                        | ","
                        | "="
                        | ":"
                        | "("
                        | "const"
                        | "noexcept"
                        | "->"
                        | "override"
                        | "&"
                        | "*"
                        | "&&"
                        | "try"
                )
                && !(self.is_ident(j) && self.s(j + 1) == "(" && !call)
            {
                self.i = j;
                return;
            }
            if call
                && (macro_like(s) || self.fn_macros.contains(s))
                && self.s(j) == ";"
                && self.scopes[scope as usize].kind != SK::Class
            {
                // `DECLARE_THING(x);` at file scope.
                self.i = j + 1;
                return;
            }
            // `TEST(Suite, Name) { ... }` and similar function-defining macros.
            if call
                && self.s(j) == "{"
                && macro_like(s)
                && self.scopes[scope as usize].kind != SK::Class
            {
                let open = j;
                let end = self.after(open);
                let id = self.add(
                    scope,
                    Kind::Function,
                    self.i,
                    (self.off(start), self.end_off(end)),
                    String::new(),
                );
                let fs = self.scope(
                    SK::Function,
                    if tscope != NONE { tscope } else { scope },
                    self.off(self.i + 1),
                    self.end_off(end),
                    id,
                    "",
                );
                {
                    let sig = self.spell(self.i + 1, j);
                    let d = &mut self.decls[id as usize];
                    d.flags |= flag::DEF | flag::MACRO_FN;
                    d.sig = sig.into();
                    d.body = fs;
                }
                self.i = open;
                self.body(fs, open);
                return;
            }
        }
        let spec = self.specifiers(scope, tscope, false);
        let base = self.type_text(&spec.ty);
        let mut first = true;
        loop {
            let dstart = self.i;
            let Some(d) = self.declarator(false) else {
                if first && spec.record.is_some() && self.at(0) == ";" {
                    self.i += 1;
                    return;
                }
                // Recovery.
                if self.i == start {
                    self.skip_statement();
                } else if self.at(0) == ";" {
                    self.i += 1;
                } else if self.at(0) != "}" {
                    self.skip_statement();
                }
                let _ = dstart;
                return;
            };
            first = false;
            let Some((n, nend)) = d.name else {
                self.skip_statement();
                return;
            };
            let sc_kind = self.scopes[scope as usize].kind;
            let in_class = sc_kind == SK::Class;
            let mut is_fn = d.params.is_some() && !d.fnptr;
            if is_fn && let Some((pa, pb)) = d.params {
                if !spec.has_type
                    && !d.dtor
                    && !d.operator
                    && !self.constructor_like(scope, spec.start.max(n.min(dstart)), pa, n)
                    && !in_class
                {
                    // `foo(x)` without a type at file scope: implicit int (C)
                    // or a macro. Treat as a function when params look right.
                    is_fn = self.looks_like_params(pa, pb, false);
                } else if spec.has_type
                    && !self.looks_like_params(
                        pa,
                        pb,
                        sc_kind == SK::Block || sc_kind == SK::Function,
                    )
                {
                    is_fn = false;
                }
            }
            let name_text = if d.operator {
                self.spell(n, nend)
            } else {
                self.s(n).to_string()
            };
            if is_fn {
                let (pa, pb) = d.params.unwrap();
                let (quals, qflags) = self.quals();
                let mut ret = format!(
                    "{base}{}",
                    if d.ptr.is_empty() {
                        String::new()
                    } else {
                        d.ptr.clone()
                    }
                );
                if self.at(0) == "->" {
                    // Trailing return type.
                    let a = self.i + 1;
                    let mut j = a;
                    while j < self.t.len()
                        && !matches!(
                            self.s(j),
                            "{" | ";" | "=" | "override" | "final" | "requires"
                        )
                    {
                        if self.s(j) == "<" {
                            j = self.angles(j).unwrap_or(j + 1);
                            continue;
                        }
                        if matches!(self.s(j), "(" | "[") {
                            j = self.after(j);
                            continue;
                        }
                        j += 1;
                    }
                    ret = self.spell(a, j);
                    self.i = j;
                }
                let (quals2, qflags2) = self.quals();
                let quals = if quals2.is_empty() {
                    quals
                } else {
                    format!("{quals} {quals2}")
                };
                let kind = if d.dtor {
                    Kind::Destructor
                } else if !spec.has_type
                    && !d.operator
                    && (in_class || !d.qual.is_empty())
                    && self.constructor_like(
                        scope,
                        if d.qual.is_empty() { n } else { dstart },
                        pa,
                        n,
                    )
                {
                    Kind::Constructor
                } else if in_class || (!d.qual.is_empty() && spec.flags & flag::FRIEND == 0) {
                    Kind::Method
                } else {
                    Kind::Function
                };
                let mut flags = spec.flags | qflags | qflags2 | extra;
                if spec.deprecated {
                    flags |= flag::DEPRECATED;
                }
                if self.s(pb - 2) == "..." {
                    flags |= flag::VARIADIC;
                }
                match (self.at(0), self.at(1)) {
                    ("=", "0") => {
                        flags |= flag::PURE;
                        self.i += 2;
                    }
                    ("=", "default") => {
                        flags |= flag::DEFAULTED | flag::DEF;
                        self.i += 2;
                    }
                    ("=", "delete") => {
                        flags |= flag::DELETED | flag::DEF;
                        self.i += 2;
                    }
                    _ => {}
                }
                let sig = self.spell(pa, pb);
                let id = self.add(
                    scope,
                    kind,
                    n,
                    (self.off(spec.start.min(start)), self.off(self.i)),
                    ret,
                );
                if d.operator {
                    let (a, b) = (self.t[n].start, self.t[nend - 1].end);
                    self.decls[id as usize].name = (a, b);
                }
                {
                    let dd = &mut self.decls[id as usize];
                    dd.sig = sig.into();
                    dd.quals = quals.into();
                    dd.qual = d.qual.clone().into();
                    dd.flags |= flags;
                    if !tparams.is_empty() {
                        dd.tparams = tparams.clone().into();
                    }
                    if flags & flag::FRIEND != 0 {
                        // Friend declarations do not declare members.
                    }
                }
                let parent = if tscope != NONE { tscope } else { scope };
                let try_block = self.at(0) == "try";
                if try_block {
                    self.i += 1;
                }
                // Constructor initializer list.
                if self.at(0) == ":" {
                    self.i += 1;
                    let init_start = self.i;
                    loop {
                        if let Some((e, _)) = self.qname(self.i) {
                            self.i = e;
                        }
                        if matches!(self.at(0), "(" | "{") {
                            self.i = self.after(self.i);
                        } else {
                            break;
                        }
                        if self.at(0) == "..." {
                            self.i += 1;
                        }
                        if self.at(0) == "," {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                    self.decls[id as usize].init = (self.off(init_start), self.end_off(self.i));
                }
                if self.at(0) == "{" {
                    let open = self.i;
                    let end = self.after(open);
                    let fs = self.scope(
                        SK::Function,
                        parent,
                        self.t[pa].start,
                        self.end_off(end),
                        id,
                        &name_text,
                    );
                    let stop = self.end_off(end);
                    {
                        let dd = &mut self.decls[id as usize];
                        dd.flags |= flag::DEF;
                        dd.body = fs;
                        dd.extent.1 = stop;
                    }
                    self.params(fs, pa, pb, id);
                    // Initializer list expressions may contain lambdas.
                    let init = self.decls[id as usize].init;
                    if self.full && init.1 > init.0 {
                        let a = self.t.partition_point(|t| t.start < init.0);
                        self.expr(fs, a, open);
                    }
                    self.body(fs, open);
                    if try_block {
                        while self.at(0) == "catch" {
                            self.handler(fs);
                        }
                    }
                    return;
                }
                // A declaration: give parameters their own scope for hover.
                if self.full {
                    let ps = self.scope(
                        SK::Function,
                        parent,
                        self.t[pa].start,
                        self.t[pb - 1].end,
                        id,
                        &name_text,
                    );
                    self.decls[id as usize].body = ps;
                    self.params(ps, pa, pb, id);
                }
                self.decls[id as usize].extent.1 =
                    self.end_off(self.i + (self.at(0) == ";") as usize);
                match self.at(0) {
                    "," => {
                        self.i += 1;
                        continue;
                    }
                    ";" => {
                        self.i += 1;
                        return;
                    }
                    _ => {
                        self.skip_statement();
                        return;
                    }
                }
            }
            // Variable, field or parameter-like declaration.
            let kind = match sc_kind {
                SK::Class => {
                    if spec.flags & flag::FRIEND != 0 {
                        self.skip_init();
                        if self.at(0) == "," {
                            self.i += 1;
                            continue;
                        }
                        if self.at(0) == ";" {
                            self.i += 1;
                        }
                        return;
                    }
                    Kind::Field
                }
                SK::Block | SK::Function | SK::Lambda => Kind::Local,
                _ => Kind::Variable,
            };
            if !spec.has_type && spec.record.is_none() && kind != Kind::Local {
                // No type at all: not a declaration we understand.
                if self.at(0) == ";" {
                    self.i += 1;
                } else {
                    self.skip_statement();
                }
                return;
            }
            let mut ty = format!("{base}{}", d.ptr);
            if d.fnptr {
                if let Some((pa, pb)) = d.params {
                    ty = format!("{base}{}{}", d.array, self.spell(pa, pb));
                }
            } else {
                ty.push_str(&d.array);
            }
            let id = self.add(
                scope,
                kind,
                n,
                (self.off(spec.start.min(start)), self.off(self.i)),
                ty,
            );
            {
                let dd = &mut self.decls[id as usize];
                dd.flags |= spec.flags | extra;
                if spec.deprecated {
                    dd.flags |= flag::DEPRECATED;
                }
                if d.fnptr {
                    dd.flags |= flag::FNPTR;
                }
                dd.qual = d.qual.into();
                if spec.flags & flag::EXTERN == 0 {
                    dd.flags |= flag::DEF;
                }
                if !tparams.is_empty() {
                    dd.tparams = tparams.clone().into();
                }
            }
            // Bit-field width.
            if self.at(0) == ":" && kind == Kind::Field {
                self.i += 1;
                while !self.eof() && !matches!(self.at(0), ";" | "," | "=" | "{" | "}") {
                    self.i += 1;
                }
            }
            let init_start = self.i;
            if !d.fnptr
                && let Some((pa, pb)) = d.params
            {
                // Direct initialization `T x(args)` parsed as params.
                self.decls[id as usize].init = (self.t[pa].start, self.t[pb - 1].end);
                if self.full {
                    self.expr(scope, pa, pb);
                }
            }
            self.skip_attrs();
            if matches!(self.at(0), "=" | "{") {
                let a = if self.at(0) == "=" {
                    self.i + 1
                } else {
                    self.i
                };
                self.skip_init();
                self.decls[id as usize].init = (self.off(a), self.end_off(self.i));
                if self.full {
                    self.expr(scope, a, self.i);
                }
            }
            let _ = init_start;
            self.decls[id as usize].extent.1 = self.end_off(self.i);
            match self.at(0) {
                "," => {
                    self.i += 1;
                }
                ";" => {
                    self.i += 1;
                    return;
                }
                _ => {
                    if self.at(0) != "}" {
                        self.skip_statement();
                    }
                    return;
                }
            }
        }
    }

    /// Skip an initializer up to `,` or `;` at depth 0.
    fn skip_init(&mut self) {
        while !self.eof() {
            match self.at(0) {
                "," | ";" | "}" | ")" => return,
                "(" | "[" | "{" => self.i = self.after(self.i),
                "<" => {
                    // Template arguments may contain commas.
                    if self.i > 0
                        && self.kind(self.i - 1) == K::Ident
                        && let Some(e) = self.angles(self.i)
                        && matches!(self.s(e), "(" | "{" | "::" | "," | ";" | ")")
                    {
                        self.i = e;
                        continue;
                    }
                    self.i += 1;
                }
                _ => self.i += 1,
            }
        }
    }

    fn params(&mut self, fs: u32, pa: usize, pb: usize, owner: u32) {
        let close = pb - 1;
        let mut a = pa + 1;
        let mut i = a;
        let mut index = 0;
        while i <= close {
            let s = self.s(i);
            if i == close || s == "," {
                if a < i {
                    if let Some(p) = self.param(fs, a, i) {
                        self.decls[p as usize].aux = index;
                    }
                    index += 1;
                }
                a = i + 1;
                i += 1;
                continue;
            }
            match s {
                "(" | "[" | "{" => {
                    i = self.after(i);
                    continue;
                }
                "<" => {
                    if let Some(e) = self.angles_in(i, true) {
                        i = e;
                        continue;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let _ = owner;
    }

    fn param(&mut self, fs: u32, a: usize, b: usize) -> Option<u32> {
        if a + 1 == b && self.s(a) == "void" {
            return None;
        }
        // Default argument.
        let mut end = a;
        while end < b && self.s(end) != "=" {
            match self.s(end) {
                "(" | "[" | "{" => {
                    end = self.after(end);
                    continue;
                }
                "<" => {
                    if let Some(e) = self.angles(end) {
                        end = e;
                        continue;
                    }
                }
                _ => {}
            }
            end += 1;
        }
        let end = end.min(b);
        // Function pointer parameter `int (*cb)(int)`.
        let mut name = None;
        let mut fnptr = false;
        for i in a..end {
            if self.s(i) == "(" && matches!(self.s(i + 1), "*" | "&" | "^") {
                let close = self.after(i) - 1;
                if let Some(n) = (i..close).rev().find(|&j| self.is_ident(j)) {
                    name = Some(n);
                    fnptr = true;
                }
                break;
            }
        }
        if name.is_none() {
            let mut j = end;
            // Skip array suffixes.
            while j > a && self.s(j - 1) == "]" {
                let open = self.pair[j - 1] as usize;
                if open == NONE as usize || open < a {
                    break;
                }
                j = open;
            }
            if j > a + 1 && self.is_ident(j - 1) && !is_type_keyword(self.s(j - 1)) {
                let prev = self.s(j - 2);
                if prev != "::"
                    && (self.kind(j - 2) == K::Ident
                        || matches!(prev, "*" | "&" | "&&" | ">" | "..." | "]" | ")"))
                {
                    name = Some(j - 1);
                }
            }
        }
        let Some(n) = name else {
            return None;
        };
        let ty = if fnptr {
            let p = (a..end).find(|&i| self.s(i) == "(").unwrap_or(a);
            let inner_close = self.after(p);
            let mut t = self.spell(a, p);
            t.push_str("(*)");
            t.push_str(&self.spell(inner_close, end));
            t
        } else {
            let mut t = self.spell(a, n);
            t.push_str(&self.spell(n + 1, end));
            t
        };
        let ty = strip_storage(&ty);
        let id = self.add(fs, Kind::Parameter, n, (self.off(a), self.end_off(b)), ty);
        let init = (self.off(end + 1), self.end_off(b));
        let d = &mut self.decls[id as usize];
        d.flags |= flag::DEF;
        if end < b {
            d.init = init;
        }
        Some(id)
    }

    // ── Function bodies ────────────────────────────────────────────────

    fn body(&mut self, fs: u32, open: usize) {
        let end = self.after(open);
        if !self.full || self.depth >= MAX_DEPTH {
            self.i = end;
            return;
        }
        self.depth += 1;
        self.i = open + 1;
        self.block_items(fs, end - 1);
        self.depth -= 1;
        self.i = end;
    }

    fn block_items(&mut self, scope: u32, close: usize) {
        while self.i < close && !self.eof() {
            let before = self.i;
            self.statement(scope, close);
            if self.i == before {
                self.i += 1;
            }
        }
    }

    fn handler(&mut self, scope: u32) {
        // catch ( decl ) { ... }
        let kw = self.i;
        self.i += 1;
        if self.at(0) != "(" {
            return;
        }
        let pa = self.i;
        let pb = self.after(pa);
        self.i = pb;
        if self.at(0) != "{" {
            return;
        }
        let open = self.i;
        let end = self.after(open);
        let bs = self.scope(SK::Block, scope, self.off(kw), self.end_off(end), NONE, "");
        if self.s(pa + 1) != "..."
            && let Some(p) = self.param(bs, pa + 1, pb - 1)
        {
            self.decls[p as usize].kind = Kind::Local;
        }
        self.depth += 1;
        self.i = open + 1;
        if self.depth < MAX_DEPTH {
            self.block_items(bs, end - 1);
        }
        self.depth -= 1;
        self.i = end;
    }

    /// One statement inside a function body.
    fn statement(&mut self, scope: u32, close: usize) {
        let s = self.at(0);
        match s {
            "{" => {
                let open = self.i;
                let end = self.after(open).min(close + 1);
                let bs = self.scope(
                    SK::Block,
                    scope,
                    self.off(open),
                    self.end_off(end),
                    NONE,
                    "",
                );
                self.depth += 1;
                self.i = open + 1;
                if self.depth < MAX_DEPTH {
                    self.block_items(bs, end - 1);
                }
                self.depth -= 1;
                self.i = end;
            }
            ";" => self.i += 1,
            "if" | "while" | "switch" | "for" => {
                let kw = self.i;
                self.i += 1;
                if self.at(0) == "constexpr" || self.at(0) == "consteval" || self.at(0) == "!" {
                    self.i += 1;
                }
                if self.at(0) != "(" {
                    if s == "if" && self.at(0) == "{" {
                        // `if consteval {`
                    } else {
                        return;
                    }
                }
                let ss = self.scope(SK::Block, scope, self.off(kw), self.off(kw), NONE, "");
                if self.at(0) == "(" {
                    let pa = self.i;
                    let pb = self.after(pa);
                    self.condition(ss, pa, pb, s == "for");
                    self.i = pb;
                }
                self.sub_statement(ss, close);
                if s == "if" && self.at(0) == "else" {
                    self.i += 1;
                    self.sub_statement(ss, close);
                }
                self.scopes[ss as usize].end = self.end_off(self.i);
            }
            "do" => {
                self.i += 1;
                self.sub_statement(scope, close);
                if self.at(0) == "while" {
                    self.i += 1;
                    if self.at(0) == "(" {
                        let pb = self.after(self.i);
                        self.expr(scope, self.i, pb);
                        self.i = pb;
                    }
                }
                if self.at(0) == ";" {
                    self.i += 1;
                }
            }
            "else" => {
                self.i += 1;
                self.sub_statement(scope, close);
            }
            "try" => {
                self.i += 1;
                self.statement(scope, close);
                while self.at(0) == "catch" {
                    self.handler(scope);
                }
            }
            "case" => {
                self.i += 1;
                while self.i < close && self.at(0) != ":" {
                    if matches!(self.at(0), "(" | "[" | "{") {
                        self.i = self.after(self.i);
                        continue;
                    }
                    if self.at(0) == "::" {
                        self.i += 1;
                    }
                    self.i += 1;
                }
                self.i += 1;
            }
            "default" if self.at(1) == ":" => self.i += 2,
            "return" | "co_return" | "co_yield" | "throw" | "goto" | "break" | "continue" => {
                let a = self.i + 1;
                self.expr_statement(scope, a, close);
            }
            "public" | "private" | "protected" => self.i += 1,
            "class" | "struct" | "union" | "enum" | "typedef" | "using" | "namespace"
            | "static_assert" | "template" => {
                self.decl(scope, NONE, String::new());
            }
            "asm" | "__asm__" | "__asm" => self.skip_statement(),
            _ => {
                // Label?
                if self.is_ident(self.i) && self.at(1) == ":" && self.at(2) != ":" {
                    self.i += 2;
                    return;
                }
                // Structured binding: `const auto& [a, b] = expr;`
                let mut j = self.i;
                while matches!(
                    self.s(j),
                    "const" | "volatile" | "static" | "constexpr" | "thread_local"
                ) {
                    j += 1;
                }
                if self.s(j) == "auto" {
                    j += 1;
                    if matches!(self.s(j), "&" | "&&") {
                        j += 1;
                    }
                    if self.s(j) == "[" {
                        let mut e = j;
                        while e < close && self.s(e) != ";" {
                            if matches!(self.s(e), "(" | "[" | "{") {
                                e = self.after(e);
                                continue;
                            }
                            e += 1;
                        }
                        self.simple_bounded(scope, e);
                        self.i = (e + 1).min(close.max(e));
                        return;
                    }
                }
                if self.is_declaration(self.i, close) {
                    self.simple(scope, NONE, String::new(), 0);
                } else {
                    self.expr_statement(scope, self.i, close);
                }
            }
        }
    }

    fn sub_statement(&mut self, scope: u32, close: usize) {
        if self.i >= close {
            return;
        }
        self.depth += 1;
        if self.depth < MAX_DEPTH {
            self.statement(scope, close);
        } else {
            self.skip_statement();
        }
        self.depth -= 1;
    }

    fn expr_statement(&mut self, scope: u32, a: usize, close: usize) {
        let mut i = a;
        while i < close {
            match self.s(i) {
                ";" => {
                    self.expr(scope, a, i);
                    self.i = i + 1;
                    return;
                }
                "(" | "[" | "{" => i = self.after(i),
                "}" => break,
                _ => i += 1,
            }
        }
        let e = i.min(close);
        self.expr(scope, a, e);
        self.i = e;
    }

    /// Parse the parenthesized head of `if`, `while`, `switch` or `for`.
    fn condition(&mut self, ss: u32, pa: usize, pb: usize, is_for: bool) {
        let close = pb - 1;
        let mut i = pa + 1;
        // Split by top-level `;` (init-statements) and `:` (range-for).
        let mut parts = Vec::new();
        let mut a = i;
        let mut colon = None;
        while i < close {
            match self.s(i) {
                ";" => {
                    parts.push((a, i));
                    a = i + 1;
                }
                ":" if is_for && parts.is_empty() && colon.is_none() => colon = Some(i),
                "(" | "[" | "{" => {
                    i = self.after(i);
                    continue;
                }
                "?" => {
                    // Skip the conditional's ':'.
                    let mut j = i + 1;
                    while j < close && self.s(j) != ":" {
                        if matches!(self.s(j), "(" | "[" | "{") {
                            j = self.after(j);
                            continue;
                        }
                        j += 1;
                    }
                    i = j + 1;
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
        parts.push((a, close));
        if let Some(c) = colon {
            // Range-based for: `decl : range`.
            let save = self.i;
            self.i = pa + 1;
            let before = self.decls.len();
            self.range_decl(ss, pa + 1, c);
            for d in &mut self.decls[before..] {
                d.flags |= flag::RANGE_FOR;
                d.init = (self.t[c + 1].start, self.t[close - 1].end);
            }
            self.expr(ss, c + 1, close);
            self.i = save;
            return;
        }
        for (a, b) in parts {
            if a >= b {
                continue;
            }
            if self.is_declaration(a, b) {
                let save = self.i;
                self.i = a;
                self.simple_bounded(ss, b);
                self.i = save;
            } else {
                self.expr(ss, a, b);
            }
        }
    }

    fn range_decl(&mut self, ss: u32, a: usize, b: usize) {
        // Structured binding `auto& [k, v]`.
        if let Some(open) = (a..b).find(|&i| self.s(i) == "[") {
            let close = self.after(open) - 1;
            let ty = self.spell(a, open);
            let mut idx = 0;
            for i in open + 1..close {
                if self.is_ident(i) {
                    let id = self.add(
                        ss,
                        Kind::Local,
                        i,
                        (self.off(a), self.end_off(b)),
                        ty.clone(),
                    );
                    let d = &mut self.decls[id as usize];
                    d.flags |= flag::DEF | flag::BINDING;
                    d.aux = idx;
                    idx += 1;
                }
            }
            return;
        }
        let save = self.i;
        self.i = a;
        self.simple_bounded(ss, b);
        self.i = save;
    }

    /// A declaration ending at token `b` (exclusive) rather than `;`.
    fn simple_bounded(&mut self, scope: u32, b: usize) {
        let spec = self.specifiers(scope, NONE, false);
        let base = self.type_text(&spec.ty);
        // Structured binding in a condition or init statement.
        if self.at(0) == "[" || (matches!(self.at(0), "&" | "&&") && self.at(1) == "[") {
            if self.at(0) != "[" {
                self.i += 1;
            }
            let open = self.i;
            let close = self.after(open) - 1;
            let mut idx = 0;
            for i in open + 1..close {
                if self.is_ident(i) {
                    let id = self.add(
                        scope,
                        Kind::Local,
                        i,
                        (self.off(spec.start), self.end_off(b)),
                        base.clone(),
                    );
                    let init = (self.off(close + 2), self.end_off(b));
                    let d = &mut self.decls[id as usize];
                    d.flags |= flag::DEF | flag::BINDING;
                    d.aux = idx;
                    d.init = init;
                    idx += 1;
                }
            }
            self.expr(scope, close + 1, b);
            self.i = b;
            return;
        }
        while self.i < b {
            let Some(d) = self.declarator(false) else {
                break;
            };
            let Some((n, _)) = d.name else { break };
            let mut ty = format!("{base}{}", d.ptr);
            ty.push_str(&d.array);
            let id = self.add(
                scope,
                Kind::Local,
                n,
                (self.off(spec.start), self.end_off(b)),
                ty,
            );
            self.decls[id as usize].flags |= flag::DEF | spec.flags;
            if let Some((pa, pb)) = d.params {
                self.decls[id as usize].init = (self.t[pa].start, self.t[pb - 1].end);
                self.expr(scope, pa, pb);
            }
            if matches!(self.at(0), "=" | "{") {
                let a = if self.at(0) == "=" {
                    self.i + 1
                } else {
                    self.i
                };
                let mut j = a;
                while j < b && self.s(j) != "," {
                    if matches!(self.s(j), "(" | "[" | "{") {
                        j = self.after(j);
                        continue;
                    }
                    j += 1;
                }
                let j = j.min(b);
                self.decls[id as usize].init = (self.off(a), self.end_off(j));
                self.expr(scope, a, j);
                self.i = j;
            }
            if self.at(0) == "," && self.i < b {
                self.i += 1;
            } else {
                break;
            }
        }
        self.i = b;
    }

    /// Does a declaration start at `i`?
    fn is_declaration(&self, i: usize, close: usize) -> bool {
        let s = self.s(i);
        if is_type_keyword(s)
            || is_storage(s)
            || is_cv(s)
            || matches!(
                s,
                "struct"
                    | "class"
                    | "union"
                    | "enum"
                    | "typedef"
                    | "decltype"
                    | "using"
                    | "__typeof__"
                    | "typeof"
            )
        {
            // `int(x)` functional cast at statement start is rare.
            return s != "decltype" || {
                let e = self.after(i + 1);
                self.is_ident(e) || matches!(self.s(e), "*" | "&" | "&&")
            };
        }
        if s == "[" && self.s(i + 1) == "[" {
            return true;
        }
        if !self.is_ident(i) && s != "::" {
            return false;
        }
        if self.quiet.contains(s) && self.is_ident(i + 1) {
            return true;
        }
        let Some((e, _)) = self.qname(i) else {
            return false;
        };
        if e >= close {
            return false;
        }
        let mut j = e;
        // Pointer operators and cv.
        let mut ptr = false;
        while matches!(self.s(j), "*" | "&" | "&&") || is_cv(self.s(j)) {
            if !is_cv(self.s(j)) {
                ptr = true;
            }
            j += 1;
        }
        if self.s(j) == "["
            && self.s(j.saturating_sub(1)) != "]"
            && (ptr || j == e)
            && self.s(i) == "auto"
        {
            return true;
        }
        if !self.is_ident(j) {
            // `auto [a, b] = ...` handled through `auto` above.
            return false;
        }
        let after = self.s(j + 1);
        if ptr {
            // `a * b;` vs `T* p;` — require a following declarator token.
            let lhs_typeish = e > i + 1
                || self.s(e.saturating_sub(1)) == ">"
                || self
                    .s(i)
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_uppercase())
                || self.s(i).ends_with("_t");
            return matches!(after, "=" | ";" | "," | "[" | "{" | ")" | ":")
                && (lhs_typeish || matches!(after, "=" | "{" | "[") || after == ";");
        }
        matches!(after, "=" | ";" | "," | "[" | "{" | "(" | ":")
            && !(after == "("
                && self.is_ident(j)
                && macro_like(self.s(i))
                && self.newline_between(e - 1, j))
    }

    /// Scan an expression range for lambdas and nested blocks.
    fn expr(&mut self, scope: u32, a: usize, b: usize) {
        if !self.full {
            return;
        }
        let mut i = a;
        let b = b.min(self.t.len());
        while i < b {
            let s = self.s(i);
            if s == "[" && self.s(i + 1) != "[" {
                // Lambda introducer: `[` where an operand is not expected
                // to be indexed.
                let prev = if i > 0 { self.s(i - 1) } else { "" };
                let prev_operand = i > a
                    && (self.kind(i - 1) == K::Ident && !is_keyword(prev, self.cpp)
                        || matches!(prev, ")" | "]" | ">")
                        || matches!(self.kind(i - 1), K::Str | K::Number))
                    || (i == a
                        && i > 0
                        && self.kind(i - 1) == K::Ident
                        && !is_keyword(prev, self.cpp)
                        && prev != "return"
                        && !matches!(prev, "=" | "(" | ","));
                let after = self.after(i);
                let next = self.s(after);
                if !prev_operand
                    && (matches!(
                        next,
                        "(" | "{" | "mutable" | "->" | "constexpr" | "noexcept" | "<"
                    ) || (next == "[" && self.s(after + 1) == "["))
                {
                    i = self.lambda(scope, i);
                    continue;
                }
                i = after;
                continue;
            }
            match s {
                "(" | "{" => {
                    // Recurse into groups to find nested lambdas.
                    let e = self.after(i);
                    if self.depth < MAX_DEPTH {
                        self.depth += 1;
                        self.expr(scope, i + 1, e - 1);
                        self.depth -= 1;
                    }
                    i = e;
                }
                _ => i += 1,
            }
        }
    }

    fn lambda(&mut self, scope: u32, open: usize) -> usize {
        let cap_end = self.after(open);
        let mut i = cap_end;
        let ls = self.scope(SK::Lambda, scope, self.off(open), self.off(open), NONE, "");
        // Init captures `[x = expr, &y = z]`.
        let mut j = open + 1;
        while j + 1 < cap_end {
            if self.is_ident(j) && self.s(j + 1) == "=" {
                let n = j;
                let a = j + 2;
                let mut k = a;
                while k < cap_end - 1 && self.s(k) != "," {
                    if matches!(self.s(k), "(" | "[" | "{") {
                        k = self.after(k);
                        continue;
                    }
                    k += 1;
                }
                let id = self.add(
                    ls,
                    Kind::Local,
                    n,
                    (self.off(n), self.end_off(k)),
                    "auto".into(),
                );
                let init = (self.off(a), self.end_off(k));
                let d = &mut self.decls[id as usize];
                d.flags |= flag::DEF;
                d.init = init;
                j = k;
                continue;
            }
            j += 1;
        }
        if self.s(i) == "<"
            && let Some(e) = self.angles(i)
        {
            i = e;
        }
        let mut owner_sig = None;
        if self.s(i) == "(" {
            let pb = self.after(i);
            owner_sig = Some((i, pb));
            self.params(ls, i, pb, NONE);
            i = pb;
        }
        // Specifiers and trailing return type.
        let mut ret = String::new();
        while i < self.t.len() && !matches!(self.s(i), "{" | ";" | ")" | "," | "}") {
            if self.s(i) == "->" {
                let a = i + 1;
                let mut k = a;
                while k < self.t.len() && self.s(k) != "{" {
                    if self.s(k) == "<" {
                        k = self.angles(k).unwrap_or(k + 1);
                        continue;
                    }
                    k += 1;
                }
                ret = self.spell(a, k);
                i = k;
                break;
            }
            if matches!(self.s(i), "(" | "[") {
                i = self.after(i);
                continue;
            }
            i += 1;
        }
        let _ = (owner_sig, ret);
        if self.s(i) != "{" {
            self.scopes[ls as usize].end = self.end_off(i);
            return i.max(open + 1);
        }
        let end = self.after(i);
        self.scopes[ls as usize].end = self.end_off(end);
        let save = self.i;
        self.depth += 1;
        if self.depth < MAX_DEPTH {
            self.i = i + 1;
            self.block_items(ls, end - 1);
        }
        self.depth -= 1;
        self.i = save;
        end
    }
}

fn strip_storage(ty: &str) -> String {
    let mut out = ty.trim().to_string();
    for w in ["register ", "static ", "inline ", "constexpr ", "extern "] {
        if let Some(rest) = out.strip_prefix(w) {
            out = rest.to_string();
        }
    }
    out
}

fn unbalanced(diags: &mut Vec<Diag>, t: Tok, msg: String) {
    diags.push(Diag {
        start: t.start,
        end: t.end,
        msg,
        severity: 1,
        code: "unbalanced",
    });
}

/// How many braces a macro body closes, then opens.
pub fn brace_effect(src: &str, body: &[Tok]) -> (u8, u8) {
    let (mut closes, mut opens) = (0u8, 0u8);
    for t in body {
        match t.text(src) {
            "{" => opens = opens.saturating_add(1),
            "}" if opens > 0 => opens -= 1,
            "}" => closes = closes.saturating_add(1),
            _ => {}
        }
    }
    (closes, opens)
}

/// Precompute matching brackets. Mismatches are reported as diagnostics.
/// Uses of macros whose bodies close or open braces count as braces.
fn pairs(
    src: &str,
    toks: &[Tok],
    macros: Option<impl Fn(&str) -> (u8, u8)>,
    diags: &mut Vec<Diag>,
) -> Vec<u32> {
    let mut pair = vec![NONE; toks.len()];
    let mut stack: Vec<(usize, u8)> = Vec::new();
    let close = |stack: &mut Vec<(usize, u8)>,
                 pair: &mut Vec<u32>,
                 diags: &mut Vec<Diag>,
                 i: usize,
                 want: u8| {
        let t = toks[i];
        let Some(pos) = stack.iter().rposition(|&(_, k)| k == want) else {
            unbalanced(diags, t, format!("Unmatched '{}'", t.text(src)));
            return;
        };
        let inner = stack.len() - pos - 1;
        if inner > 0 && (want == b'{' || inner <= 2) {
            for &(o, _) in &stack[pos + 1..] {
                let ot = toks[o];
                unbalanced(diags, ot, format!("Unclosed '{}'", ot.text(src)));
            }
            stack.truncate(pos + 1);
        } else if inner > 0 {
            unbalanced(diags, t, format!("Unmatched '{}'", t.text(src)));
            return;
        }
        let (o, _) = stack.pop().unwrap();
        pair[o] = i as u32;
        pair[i] = o as u32;
    };
    for (i, t) in toks.iter().enumerate() {
        if t.kind == K::Ident {
            if let Some(macros) = &macros {
                let (c, o) = macros(t.text(src));
                for _ in 0..c {
                    close(&mut stack, &mut pair, diags, i, b'{');
                }
                for _ in 0..o {
                    stack.push((i, b'{'));
                }
            }
            continue;
        }
        if t.kind != K::Punct {
            continue;
        }
        // Longer punctuation never starts with a bracket.
        match src.as_bytes()[t.start as usize] {
            open @ (b'(' | b'[' | b'{') => stack.push((i, open)),
            b')' => close(&mut stack, &mut pair, diags, i, b'('),
            b']' => close(&mut stack, &mut pair, diags, i, b'['),
            b'}' => close(&mut stack, &mut pair, diags, i, b'{'),
            _ => {}
        }
    }
    for &(o, _) in &stack {
        let ot = toks[o];
        unbalanced(diags, ot, format!("Unclosed '{}'", ot.text(src)));
    }
    pair
}

/// Some(true) for C++ sources, Some(false) for C sources, None for
/// headers whose dialect depends on the project.
pub fn is_cpp_path(uri: &str) -> Option<bool> {
    let ext = uri.rsplit('.').next().unwrap_or("");
    if ext == "C" {
        return Some(true);
    }
    match ext.to_ascii_lowercase().as_str() {
        "c" => Some(false),
        "h" => None,
        "cpp" | "cc" | "cxx" | "c++" | "cp" | "hpp" | "hh" | "hxx" | "h++" | "ipp" | "tpp"
        | "inl" | "ixx" | "cppm" | "tcc" | "txx" | "cu" | "cuh" => Some(true),
        _ => None,
    }
}

impl Doc {
    pub fn parse(text: String, cpp: bool, env: &Env, full: bool) -> Doc {
        let lexed = lex::lex(&text);
        let mut env = env.clone();
        env.cpp = cpp;
        let pre = pp::analyze(&text, &lexed, &env);
        let mut diags: Vec<Diag> = lexed
            .errors
            .iter()
            .filter(|e| !pp::in_ranges(&pre.excluded, e.0))
            .map(|&(s, e, m)| Diag {
                start: s,
                end: e,
                msg: m.into(),
                severity: 1,
                code: "lex",
            })
            .collect();
        for (s, e, m, sev) in &pre.errors {
            diags.push(Diag {
                start: *s,
                end: *e,
                msg: m.clone(),
                severity: *sev,
                code: "pp",
            });
        }
        let toks: Vec<Tok> = if pre.excluded.is_empty() {
            lexed.toks
        } else {
            lexed
                .toks
                .into_iter()
                .filter(|t| !pp::in_ranges(&pre.excluded, t.start))
                .collect()
        };
        // This file's own macros hide those of other files.
        let mut own: HashMap<&str, (u8, u8)> = HashMap::default();
        for m in &pre.macros {
            if m.live == pp::Live::Dead {
                continue;
            }
            let effect = brace_effect(&text, &lexed.pp[m.body.clone()]);
            let name = &text[m.name.0 as usize..m.name.1 as usize];
            if effect != (0, 0) || env.brace_macros.contains_key(name) {
                own.insert(name, effect);
            }
        }
        let brace = (!own.is_empty() || !env.brace_macros.is_empty()).then_some(|name: &str| {
            let found = own.get(name).or_else(|| env.brace_macros.get(name));
            found.copied().unwrap_or((0, 0))
        });
        let pair = pairs(&text, &toks, brace, &mut diags);
        // Object-like macros with empty or specifier-only bodies vanish in
        // declarations; function-like macros are recognised as invocations.
        let mut quiet = HashSet::default();
        let mut fn_macros = HashSet::default();
        for m in &pre.macros {
            let name = &text[m.name.0 as usize..m.name.1 as usize];
            if m.params.is_some() {
                fn_macros.insert(name);
                continue;
            }
            let body = &lexed.pp[m.body.clone()];
            if body.iter().all(|t| {
                let s = t.text(&text);
                is_storage(s)
                    || is_callconv(s)
                    || matches!(s, "__attribute__" | "__declspec" | "(" | ")" | "[" | "]")
                    || (t.kind == K::Ident && s.starts_with("__"))
                    || t.kind == K::Str
                    || (t.kind == K::Ident && !is_type_keyword(s) && !is_cv(s) && body.len() > 1)
            }) && !body.iter().any(|t| is_type_keyword(t.text(&text)))
            {
                quiet.insert(name);
            }
        }
        let mut p = P {
            src: &text,
            t: &toks,
            pair: &pair,
            i: 0,
            cpp,
            full,
            decls: Vec::new(),
            scopes: Vec::new(),
            diags: Vec::new(),
            quiet: &quiet,
            fn_macros: &fn_macros,
            depth: 0,
            access: vec![Access::Public],
        };
        p.scope(SK::File, NONE, 0, text.len() as u32 + 1, NONE, "");
        p.seq(0, None);
        // Macros are declarations too.
        for m in &pre.macros {
            let d = &lexed.directives[m.dir as usize];
            p.decls.push(Decl {
                name: m.name,
                kind: Kind::Macro,
                scope: 0,
                extent: (d.start, d.end),
                ty: "".into(),
                sig: "".into(),
                quals: "".into(),
                qual: "".into(),
                tparams: "".into(),
                init: (0, 0),
                body: NONE,
                flags: flag::DEF
                    | if m.params.is_some() {
                        flag::MACRO_FN
                    } else {
                        0
                    },
                access: Access::Public,
                aux: 0,
            });
            let id = p.decls.len() as u32 - 1;
            p.scopes[0].decls.push(id);
        }
        let P {
            decls,
            scopes,
            diags: pdiags,
            ..
        } = p;
        let mut by_off: Vec<(u32, u32)> = decls
            .iter()
            .enumerate()
            .map(|(i, d)| (d.name.0, i as u32))
            .collect();
        by_off.sort_unstable();
        by_off.dedup_by_key(|e| e.0);
        let mut idents: Vec<u32> = toks
            .iter()
            .chain(lexed.pp.iter())
            .filter(|t| t.kind == K::Ident)
            .map(|t| hash(t.text(&text)))
            .collect();
        idents.sort_unstable();
        idents.dedup();
        let mut scope_order: Vec<(u32, u32)> = scopes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.start, i as u32))
            .collect();
        scope_order.sort_unstable();
        diags.extend(pdiags);
        let lines = Lines::new(&text);
        let macro_names = pre
            .macros
            .iter()
            .map(|m| text[m.name.0 as usize..m.name.1 as usize].into())
            .collect();
        Doc {
            lines,
            cpp,
            full,
            toks,
            pair,
            pp: lexed.pp,
            directives: lexed.directives,
            comments: lexed.comments,
            pre,
            decls,
            scopes,
            diags,
            macro_names,
            scope_order,
            by_off,
            idents,
            scope_names: Default::default(),
            text,
        }
    }

    /// Declarations named `name` directly in scope `s`, in declaration order.
    pub fn named_in<'a>(&'a self, s: u32, name: &'a str) -> Named<'a> {
        let decls = &self.scopes[s as usize].decls;
        if decls.len() <= INDEXED_SCOPE {
            return Named::Scan(self, name, decls.iter());
        }
        let index = self.scope_names.get_or_init(|| {
            let mut v: Vec<(u32, u32, u32)> = Vec::new();
            for (si, sc) in self.scopes.iter().enumerate() {
                if sc.decls.len() > INDEXED_SCOPE {
                    v.extend(
                        sc.decls
                            .iter()
                            .map(|&di| (si as u32, hash(self.name(&self.decls[di as usize])), di)),
                    );
                }
            }
            v.sort_unstable();
            v
        });
        let key = (s, hash(name));
        let a = index.partition_point(|e| (e.0, e.1) < key);
        let b = a + index[a..].partition_point(|e| (e.0, e.1) == key);
        Named::Indexed(self, name, index[a..b].iter())
    }

    /// The declaration whose name starts at `off`.
    pub fn decl_at(&self, off: u32) -> Option<&Decl> {
        let i = self.by_off.binary_search_by_key(&off, |e| e.0).ok()?;
        Some(&self.decls[self.by_off[i].1 as usize])
    }

    pub fn decl_index_at(&self, off: u32) -> Option<u32> {
        let i = self.by_off.binary_search_by_key(&off, |e| e.0).ok()?;
        Some(self.by_off[i].1)
    }

    /// Index of the structural token that starts at `start`. Tokens are in
    /// text order, so this is a binary search.
    pub fn tok_index(&self, start: u32) -> Option<usize> {
        let i = self.toks.partition_point(|t| t.start < start);
        (self.toks.get(i)?.start == start).then_some(i)
    }

    /// Whether a directive token starts at `start`.
    pub fn is_pp_tok(&self, start: u32) -> bool {
        let i = self.pp.partition_point(|t| t.start < start);
        self.pp.get(i).is_some_and(|t| t.start == start)
    }

    pub fn uses_ident(&self, name: &str) -> bool {
        self.idents.binary_search(&hash(name)).is_ok()
    }

    #[inline]
    pub fn name(&self, d: &Decl) -> &str {
        &self.text[d.name.0 as usize..d.name.1 as usize]
    }

    pub fn slice(&self, span: (u32, u32)) -> &str {
        self.text
            .get(span.0 as usize..span.1 as usize)
            .unwrap_or("")
    }

    /// Innermost scope containing `offset`.
    pub fn scope_at(&self, offset: u32) -> u32 {
        // The innermost containing scope is an ancestor of the last scope
        // that starts at or before the offset.
        let i = self.scope_order.partition_point(|e| e.0 <= offset);
        if i > 0 {
            let mut s = self.scope_order[i - 1].1;
            while s != NONE {
                let sc = &self.scopes[s as usize];
                if sc.start <= offset && offset < sc.end.max(sc.start + 1) {
                    return s;
                }
                s = sc.parent;
            }
            return 0;
        }
        self.scope_at_slow(offset)
    }

    fn scope_at_slow(&self, offset: u32) -> u32 {
        let mut best = 0u32;
        let mut best_len = u32::MAX;
        for (i, s) in self.scopes.iter().enumerate() {
            if s.start <= offset && offset < s.end.max(s.start + 1) {
                let len = s.end - s.start;
                if len <= best_len {
                    best = i as u32;
                    best_len = len;
                }
            }
        }
        best
    }

    /// Index of the structural token containing or ending at `offset`.
    pub fn token_at(&self, offset: u32) -> Option<usize> {
        let i = self.toks.partition_point(|t| t.end < offset);
        let t = self.toks.get(i)?;
        if t.start <= offset && offset <= t.end {
            // Prefer an identifier when the cursor touches two tokens.
            if t.end == offset
                && t.kind != K::Ident
                && let Some(n) = self.toks.get(i + 1)
                && n.start == offset
                && n.kind == K::Ident
            {
                return Some(i + 1);
            }
            if t.start == offset
                && i > 0
                && self.toks[i - 1].end == offset
                && self.toks[i - 1].kind == K::Ident
                && t.kind != K::Ident
            {
                return Some(i - 1);
            }
            return Some(i);
        }
        None
    }

    /// Qualified container of a scope, e.g. `ns::Outer::Inner`.
    pub fn container(&self, mut scope: u32) -> String {
        let mut parts: Vec<&str> = Vec::new();
        while scope != NONE {
            let s = &self.scopes[scope as usize];
            match s.kind {
                SK::Namespace | SK::Class if !s.transparent && !s.name.is_empty() => {
                    parts.push(&s.name);
                    if s.owner != NONE {
                        let q = &self.decls[s.owner as usize].qual;
                        if !q.is_empty() {
                            parts.push(q);
                        }
                    }
                }
                SK::Enum if !s.transparent && !s.name.is_empty() => parts.push(&s.name),
                SK::Function | SK::Lambda | SK::Block
                    // Locals have no qualified container. An out-of-line
                    // method body resolves through its qualifier.
                    if s.kind == SK::Function && s.owner != NONE => {
                        let q = &self.decls[s.owner as usize].qual;
                        if !q.is_empty() {
                            parts.push(q);
                        }
                    }
                _ => {}
            }
            scope = s.parent;
        }
        parts.reverse();
        let mut out = String::new();
        for p in parts {
            if let Some(stripped) = p.strip_prefix("::") {
                out.clear();
                out.push_str(stripped);
                continue;
            }
            if !out.is_empty() {
                out.push_str("::");
            }
            out.push_str(p);
        }
        out
    }

    /// Container in which a declaration's name lives (for the index).
    pub fn decl_container(&self, d: &Decl) -> String {
        let mut base = self.container(d.scope);
        if d.kind == Kind::Enumerator {
            // Enumerators are qualified by their enum scope already when it
            // is scoped; unscoped ones live in the enclosing container.
            return base;
        }
        if !d.qual.is_empty() && !d.kind.is_record() && d.kind != Kind::Enum {
            if let Some(q) = d.qual.strip_prefix("::") {
                return q.to_string();
            }
            if !base.is_empty() {
                base.push_str("::");
            }
            base.push_str(&d.qual);
        } else if !d.qual.is_empty() {
            if let Some(q) = d.qual.strip_prefix("::") {
                return q.to_string();
            }
            if !base.is_empty() {
                base.push_str("::");
            }
            base.push_str(&d.qual);
        }
        base
    }

    /// True when the declaration is local to a function.
    pub fn is_local(&self, d: &Decl) -> bool {
        let mut s = d.scope;
        while s != NONE {
            match self.scopes[s as usize].kind {
                SK::Function | SK::Block | SK::Lambda => return true,
                SK::Template => {
                    if d.kind == Kind::TemplateParam || d.kind == Kind::Parameter {
                        return true;
                    }
                }
                _ => return false,
            }
            s = self.scopes[s as usize].parent;
        }
        false
    }

    /// The doc comment attached to a declaration.
    pub fn doc_comment(&self, d: &Decl) -> Option<String> {
        let start = d.extent.0.min(d.name.0);
        let i = self.comments.partition_point(|c| c.1 <= start);
        let mut parts = Vec::new();
        // Comments immediately above.
        let mut j = i;
        let mut next_start = start;
        while j > 0 {
            let c = self.comments[j - 1];
            let gap = &self.text[c.1 as usize..next_start as usize];
            if gap.chars().filter(|&ch| ch == '\n').count() > 1 || !gap.trim().is_empty() {
                break;
            }
            parts.push(c);
            next_start = c.0;
            j -= 1;
        }
        parts.reverse();
        // A trailing comment on the declaration's last line.
        if parts.is_empty() {
            let end = d.extent.1.max(d.name.1);
            let k = self.comments.partition_point(|c| c.0 < d.name.1);
            if let Some(&c) = self.comments.get(k) {
                let gap = &self.text[end.min(c.0) as usize..c.0 as usize];
                let same_line = !self.text[d.name.1 as usize..c.0 as usize].contains('\n');
                if same_line && !gap.contains('\n') && c.0 >= end.min(c.0) {
                    parts.push(c);
                }
            }
        }
        if parts.is_empty() {
            return None;
        }
        let mut out = String::new();
        for c in parts {
            out.push_str(&clean_comment(self.slice(c)));
            out.push('\n');
        }
        let out = out.trim().to_string();
        (!out.is_empty()).then_some(out)
    }
}

pub fn hash(s: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

pub fn clean_comment(c: &str) -> String {
    let mut lines = Vec::new();
    if let Some(body) = c.strip_prefix("/*") {
        let body = body.strip_suffix("*/").unwrap_or(body);
        let body = body.trim_start_matches(['*', '!']).trim_start_matches('<');
        for l in body.lines() {
            let t = l.trim();
            let t = t
                .strip_prefix('*')
                .map_or(t, |x| x.strip_prefix(' ').unwrap_or(x));
            lines.push(t.to_string());
        }
    } else {
        for l in c.lines() {
            let t = l.trim_start();
            let t = t.trim_start_matches('/').trim_start_matches(['!', '<']);
            lines.push(t.strip_prefix(' ').unwrap_or(t).to_string());
        }
    }
    // Doxygen commands to readable text.
    let mut out = Vec::new();
    for l in lines {
        let mut l = l.trim_end().to_string();
        for (cmd, rep) in [
            ("@brief ", ""),
            ("\\brief ", ""),
            ("@return ", "**Returns** "),
            ("\\return ", "**Returns** "),
            ("@returns ", "**Returns** "),
            ("\\returns ", "**Returns** "),
            ("@note ", "**Note:** "),
            ("\\note ", "**Note:** "),
            ("@warning ", "**Warning:** "),
            ("\\warning ", "**Warning:** "),
            ("@deprecated", "**Deprecated**"),
        ] {
            l = l.replace(cmd, rep);
        }
        for p in ["@param", "\\param", "@tparam", "\\tparam"] {
            if let Some(rest) = l.trim_start().strip_prefix(p) {
                let rest = rest
                    .trim_start_matches(|c: char| {
                        c == '[' || c.is_alphabetic() || c == ']' || c == ','
                    })
                    .trim_start();
                let mut words = rest.splitn(2, char::is_whitespace);
                let name = words.next().unwrap_or("");
                let desc = words.next().unwrap_or("").trim();
                let raw = l.trim_start().strip_prefix(p).unwrap_or("").trim_start();
                let (name, desc) = if raw.starts_with('[') {
                    (name, desc)
                } else {
                    let mut w = raw.splitn(2, char::is_whitespace);
                    (w.next().unwrap_or(""), w.next().unwrap_or("").trim())
                };
                l = format!("- `{name}` {desc}");
                break;
            }
        }
        out.push(l);
    }
    // Trim blank leading/trailing lines.
    while out.first().is_some_and(|l| l.trim().is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}
