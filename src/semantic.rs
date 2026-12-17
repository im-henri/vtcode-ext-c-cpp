//! Semantic tokens and inlay hints.
use crate::lex::{K, Tok};
use crate::parse::{Doc, Kind, NONE, SK, flag, is_keyword};
use crate::resolve::{Loc, Map};
use crate::server::{Server, expr_start};
use crate::text::range_of;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "struct",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "function",
    "method",
    "macro",
    "comment",
    "concept",
];
pub const MODIFIERS: &[&str] = &[
    "declaration",
    "readonly",
    "static",
    "defaultLibrary",
    "deprecated",
];

const T_NAMESPACE: u32 = 0;
const T_TYPE: u32 = 1;
const T_CLASS: u32 = 2;
const T_ENUM: u32 = 3;
const T_STRUCT: u32 = 4;
const T_TPARAM: u32 = 5;
const T_PARAM: u32 = 6;
const T_VAR: u32 = 7;
const T_PROP: u32 = 8;
const T_ENUM_MEMBER: u32 = 9;
const T_FUNC: u32 = 10;
const T_METHOD: u32 = 11;
const T_MACRO: u32 = 12;
const T_COMMENT: u32 = 13;
const T_CONCEPT: u32 = 14;

const M_DECL: u32 = 1;
const M_READONLY: u32 = 2;
const M_STATIC: u32 = 4;
const M_LIB: u32 = 8;
const M_DEPRECATED: u32 = 16;

fn classify(d: &crate::parse::Decl) -> (u32, u32) {
    let mut m = 0;
    if d.has(flag::CONSTEXPR)
        || d.ty.starts_with("const ") && !d.ty.contains('*') && !d.ty.contains('&')
    {
        m |= M_READONLY;
    }
    if d.has(flag::STATIC) && matches!(d.kind, Kind::Field | Kind::Method) {
        m |= M_STATIC;
    }
    if d.has(flag::DEPRECATED) {
        m |= M_DEPRECATED;
    }
    let t = match d.kind {
        Kind::Namespace | Kind::NamespaceAlias => T_NAMESPACE,
        Kind::Class => T_CLASS,
        Kind::Struct | Kind::Union => T_STRUCT,
        Kind::Enum => T_ENUM,
        Kind::Enumerator => {
            m |= M_READONLY;
            T_ENUM_MEMBER
        }
        Kind::Function => T_FUNC,
        Kind::Method | Kind::Constructor | Kind::Destructor => T_METHOD,
        Kind::Field => T_PROP,
        Kind::Variable | Kind::Local => T_VAR,
        Kind::Parameter => T_PARAM,
        Kind::Typedef | Kind::Alias | Kind::Using => T_TYPE,
        Kind::Macro => T_MACRO,
        Kind::TemplateParam => T_TPARAM,
        Kind::Concept => T_CONCEPT,
    };
    // Constructors are named like their class.
    if d.kind == Kind::Constructor {
        return (T_CLASS, m);
    }
    (t, m)
}

struct Classifier<'a> {
    s: &'a Server,
    doc: &'a Doc,
    by_name: HashMap<&'a str, Vec<u32>>,
    global: HashMap<String, Option<(u32, u32)>>,
    macros: HashSet<String>,
    closure: Rc<HashSet<u32>>,
}

impl Classifier<'_> {
    fn chain(&self, off: u32) -> Vec<u32> {
        let mut v = Vec::new();
        let mut s = self.doc.scope_at(off);
        while s != NONE && v.len() < 64 {
            v.push(s);
            s = self.doc.scopes[s as usize].parent;
        }
        v
    }

    /// Kind of a name from the global index, preferring declarations that
    /// fit how it is used.
    fn global_kind(&mut self, name: &str, member: bool, call: bool) -> Option<(u32, u32)> {
        let key = format!("{name}\u{0}{member}{call}");
        if let Some(v) = self.global.get(&key) {
            return *v;
        }
        let r = self.s.r();
        let mut best: Option<(i32, (u32, u32))> = None;
        for &e in self.s.ix.entries(name).iter().take(64) {
            let Some(d) = r.d(e) else { continue };
            let decl = d.decl();
            if decl.kind == Kind::Using {
                continue;
            }
            let (t, mut m) = classify(decl);
            let builtin = self.s.ix.slot(e.doc).is_some_and(|s| s.builtin.is_some());
            if builtin {
                m |= M_LIB;
            }
            let is_member = matches!(decl.kind, Kind::Field | Kind::Method);
            let mut score = 0;
            if self.closure.contains(&e.doc) {
                score += 4;
            }
            if member == is_member {
                score += 3;
            }
            if call == decl.kind.is_function() {
                score += 2;
            }
            if call && (decl.kind.is_record() || matches!(decl.kind, Kind::Typedef | Kind::Alias)) {
                score += 1;
            }
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, (t, m)));
            }
        }
        let v = best.map(|b| b.1);
        self.global.insert(key, v);
        v
    }
}

pub fn tokens(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc) = s.doc(params)?;
    let text = &doc.text;
    let mut by_name: HashMap<&str, Vec<u32>> = HashMap::new();
    for (i, d) in doc.decls.iter().enumerate() {
        by_name.entry(doc.name(d)).or_default().push(i as u32);
    }
    let closure = s.ix.closure(id);
    let mut macros = HashSet::new();
    for &did in closure.iter() {
        if let Some(slot) = s.ix.slot(did) {
            for m in &slot.doc.pre.macros {
                if !m.guard {
                    macros.insert(slot.doc.text[m.name.0 as usize..m.name.1 as usize].to_string());
                }
            }
        }
    }
    let mut c = Classifier {
        s,
        doc: &doc,
        by_name,
        global: HashMap::new(),
        macros,
        closure,
    };
    let mut spans: Vec<(u32, u32, u32, u32)> = Vec::new();
    let toks = &doc.toks;
    for (i, t) in toks.iter().enumerate() {
        if t.kind != K::Ident {
            continue;
        }
        // A huge file colours as far as the budget goes.
        if i % 4096 == 4095 && crate::low_fuel() {
            break;
        }
        let name = t.text(text);
        if is_keyword(name, doc.cpp) || matches!(name, "override" | "final" | "import" | "module") {
            continue;
        }
        if let Some((ty, m)) = classify_token(&mut c, toks, i, *t) {
            spans.push((t.start, t.end, ty, m));
        }
    }
    // Macro names in directives.
    for t in &doc.pp {
        if t.kind == K::Ident {
            let name = t.text(text);
            if doc.decl_at(t.start).is_some_and(|d| d.kind == Kind::Macro) {
                spans.push((t.start, t.end, T_MACRO, M_DECL));
            } else if c.macros.contains(name) && name != "defined" {
                spans.push((t.start, t.end, T_MACRO, 0));
            }
        }
    }
    // Inactive preprocessor regions, line by line.
    for &(a, b) in &doc.pre.inactive {
        let mut start = a;
        let la = doc.lines.line_of(a);
        let lb = doc.lines.line_of(b.saturating_sub(1).max(a));
        for l in la..=lb {
            let ls = doc.lines.start(l).max(start);
            let le = (doc.lines.start(l)
                + doc.lines.text(text, l).trim_end_matches(['\r', '\n']).len() as u32)
                .min(b);
            if le > ls {
                spans.push((ls, le, T_COMMENT, 0));
            }
            start = ls;
        }
    }
    spans.sort_by_key(|x| (x.0, std::cmp::Reverse(x.1)));
    // Encode relative to the previous token, in UTF-16.
    let mut data: Vec<u32> = Vec::with_capacity(spans.len() * 5);
    let (mut pl, mut pc) = (0u32, 0u32);
    let mut last_end = 0;
    for (a, b, ty, m) in spans {
        if a < last_end {
            continue;
        }
        let (l, ch) = doc.lines.position(text, a);
        let (l2, ch2) = doc.lines.position(text, b);
        if l2 != l {
            continue;
        }
        let dl = l - pl;
        let dc = if dl == 0 { ch - pc } else { ch };
        data.extend_from_slice(&[dl, dc, ch2 - ch, ty, m]);
        pl = l;
        pc = ch;
        last_end = b;
    }
    Some(json!({"data": data}))
}

fn classify_token(c: &mut Classifier, toks: &[Tok], i: usize, t: Tok) -> Option<(u32, u32)> {
    let doc = c.doc;
    let text = &doc.text;
    let name = t.text(text);
    // Declarations.
    if let Some(d) = doc.decl_at(t.start) {
        let (ty, m) = classify(d);
        return Some((ty, m | M_DECL));
    }
    if c.macros.contains(name) {
        return Some((T_MACRO, 0));
    }
    let prev = if i > 0 { toks[i - 1].text(text) } else { "" };
    let next = toks.get(i + 1).map_or("", |t| t.text(text));
    let member = matches!(prev, "." | "->");
    let qualified = prev == "::";
    let call = next == "(";
    if next == "::" && !member {
        // A qualifier: namespace or class.
        return c
            .global_kind(name, false, false)
            .filter(|k| matches!(k.0, T_NAMESPACE | T_CLASS | T_STRUCT | T_ENUM | T_TYPE))
            .or(Some((T_NAMESPACE, 0)));
    }
    if !member && !qualified {
        // Local scope chain.
        if let Some(cands) = c.by_name.get(name) {
            let chain = c.chain(t.start);
            let mut best: Option<(usize, u32)> = None;
            for &di in cands {
                let d = &doc.decls[di as usize];
                let Some(pos) = chain.iter().position(|&s| s == d.scope) else {
                    continue;
                };
                let sc = &doc.scopes[d.scope as usize];
                let local = matches!(sc.kind, SK::Function | SK::Block | SK::Lambda);
                if local && d.name.0 > t.start && d.kind != Kind::Parameter {
                    continue;
                }
                if best.is_none_or(|b| pos < b.0) {
                    best = Some((pos, di));
                }
            }
            if let Some((_, di)) = best {
                return Some(classify(&doc.decls[di as usize]));
            }
        }
    }
    c.global_kind(name, member, call)
}

// ── Inlay hints ────────────────────────────────────────────────────────

pub fn inlay_hints(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc) = s.doc(params)?;
    let ((l0, c0), (l1, c1)) = range_of(&params["range"]).unwrap_or(((0, 0), (u32::MAX, 0)));
    let a = doc.lines.offset(&doc.text, l0, c0);
    let b = if l1 == u32::MAX {
        doc.text.len() as u32
    } else {
        doc.lines.offset(&doc.text, l1, c1)
    };
    let r = s.r();
    let mut out = Vec::new();
    // Deduced types for `auto` declarations and structured bindings.
    for (i, d) in doc.decls.iter().enumerate() {
        if d.name.0 < a || d.name.0 > b || out.len() > 400 {
            continue;
        }
        if !(matches!(d.kind, Kind::Local | Kind::Variable)
            && (d.ty.contains("auto") || d.has(flag::BINDING)))
        {
            continue;
        }
        let dd = crate::resolve::D {
            doc: doc.clone(),
            id,
            idx: i as u32,
        };
        let t = r.type_of(&dd, &Map::new());
        if t.is_unknown() || t.name == "<lambda>" || t.name.contains("auto") {
            continue;
        }
        let shown = t.display();
        if shown.len() > 60 {
            continue;
        }
        let (line, ch) = doc.lines.position(&doc.text, d.name.1);
        out.push(json!({"position": {"line": line, "character": ch}, "label": format!(": {shown}"), "kind": 1, "paddingLeft": false}));
    }
    // Parameter names at call sites.
    for (i, t) in doc.toks.iter().enumerate() {
        if t.start < a || t.start > b || out.len() > 800 {
            continue;
        }
        if t.text(&doc.text) != "(" || i == 0 {
            continue;
        }
        let callee = doc.toks[i - 1];
        if callee.kind != K::Ident || is_keyword(callee.text(&doc.text), doc.cpp) {
            continue;
        }
        // Skip declarations: the callee is a declared name.
        if doc.decl_at(callee.start).is_some() {
            continue;
        }
        let close = doc.pair[i];
        if close == u32::MAX || close as usize == i + 1 {
            continue;
        }
        let found = s.resolve(&r, id, &doc, callee);
        let funcs: Vec<_> = found
            .iter()
            .filter(|d| d.kind().is_function())
            .cloned()
            .collect();
        if funcs.is_empty() {
            continue;
        }
        // Arguments.
        let mut args: Vec<(usize, usize)> = Vec::new();
        let mut j = i + 1;
        let mut start = j;
        while j < close as usize {
            let s = doc.toks[j].text(&doc.text);
            if matches!(s, "(" | "[" | "{") && doc.pair[j] != u32::MAX {
                j = doc.pair[j] as usize + 1;
                continue;
            }
            if s == "," {
                args.push((start, j));
                start = j + 1;
            }
            j += 1;
        }
        args.push((start, close as usize));
        let Some(f) = crate::resolve::pick_overload(&funcs, args.len(), false) else {
            continue;
        };
        let ps = crate::resolve::params(&f.decl().sig);
        if ps.len() < 2 && ps.first().is_none_or(|p| p.name.len() <= 1) {
            // A single obvious parameter is noise.
            if ps.len() == 1
                && !matches!(doc.toks[args[0].0].kind, K::Number | K::Str | K::Char)
                && !matches!(
                    doc.toks[args[0].0].text(&doc.text),
                    "true" | "false" | "nullptr"
                )
            {
                continue;
            }
        }
        for (k, &(x, y)) in args.iter().enumerate() {
            let Some(p) = ps.get(k) else { break };
            if p.name.is_empty() || x >= y || p.text.ends_with("...") {
                continue;
            }
            let arg_text = &doc.text[doc.toks[x].start as usize..doc.toks[y - 1].end as usize];
            // The argument already says it.
            let last_word = arg_text
                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                .find(|w| !w.is_empty())
                .unwrap_or("");
            if last_word.eq_ignore_ascii_case(&p.name)
                || last_word
                    .trim_start_matches('_')
                    .eq_ignore_ascii_case(p.name.trim_start_matches('_').trim_end_matches('_'))
            {
                continue;
            }
            let (line, ch) = doc.lines.position(&doc.text, doc.toks[x].start);
            let by_ref = p.ty.contains('&') && !p.ty.contains("const");
            let label = if by_ref {
                format!("&{}:", p.name)
            } else {
                format!("{}:", p.name)
            };
            out.push(json!({"position": {"line": line, "character": ch}, "label": label, "kind": 2, "paddingRight": true}));
        }
    }
    let _ = (
        Loc {
            id,
            doc: doc.clone(),
            off: 0,
        },
        expr_start,
    );
    Some(Value::Array(out))
}
