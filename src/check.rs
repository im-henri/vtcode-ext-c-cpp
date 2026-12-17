//! Diagnostics (pulled by the host) and code actions. Semantic checks only
//! report what is certain: a class must be fully known before a missing
//! member is an error.
use crate::lex::K;
use crate::parse::{Doc, Kind, NONE, flag};
use crate::resolve::{D, Loc, Map, R};
use crate::server::{Server, Target, expr_start};
use crate::text::range_of;
use crate::types::Ty;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;

pub struct Diag {
    pub start: u32,
    pub end: u32,
    pub msg: String,
    pub severity: u8,
    pub code: &'static str,
    /// Replacement text for a quick fix over [start, end).
    pub fix: Option<(u32, u32, String, String)>,
}

pub fn diagnostic_report(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc) = s.doc(params)?;
    let items: Vec<Value> = cached_diagnostics(s, id, &doc)
        .iter()
        .map(|d| {
            let mut v = json!({
                "range": doc.lines.range(&doc.text, d.start, d.end),
                "severity": d.severity,
                "source": "C/C++",
                "message": d.msg,
                "code": d.code,
            });
            if d.severity == 4 {
                v["tags"] = json!([1]);
            }
            v
        })
        .collect();
    Some(json!({"kind": "full", "items": items}))
}

/// Diagnostics for a file, reused until the index changes: code actions ask
/// for them on every cursor move.
pub fn cached_diagnostics(s: &Server, id: u32, doc: &Rc<Doc>) -> Rc<Vec<Diag>> {
    if let Some((rev, cid, d)) = &*s.diag_cache.borrow()
        && *rev == s.ix.rev
        && *cid == id
    {
        return d.clone();
    }
    let d = Rc::new(diagnostics(s, id, doc));
    *s.diag_cache.borrow_mut() = Some((s.ix.rev, id, d.clone()));
    d
}

pub fn diagnostics(s: &Server, id: u32, doc: &Rc<Doc>) -> Vec<Diag> {
    let mut out: Vec<Diag> = doc
        .diags
        .iter()
        .map(|d| Diag {
            start: d.start,
            end: d.end.max(d.start + 1),
            msg: d.msg.clone(),
            severity: d.severity,
            code: d.code,
            fix: None,
        })
        .collect();
    // Includes that cannot be found.
    let targets = s.ix.includes(id);
    for (i, inc) in doc.pre.includes.iter().enumerate() {
        if inc.live == crate::pp::Live::Dead || targets.get(i).copied().flatten().is_some() {
            continue;
        }
        if inc.angled {
            continue;
        }
        if crate::stdlib::is_known_system_header(&inc.path) {
            continue;
        }
        out.push(Diag {
            start: inc.span.0,
            end: inc.span.1,
            msg: format!("'{}' not found in the workspace or include paths", inc.path),
            severity: 2,
            code: "include-not-found",
            fix: None,
        });
    }
    let r = s.r();
    out.extend(member_checks(s, &r, id, doc));
    out.extend(out_of_line_checks(s, &r, id, doc));
    out.extend(condition_checks(doc));
    out.sort_by_key(|d| (d.start, d.end));
    out.dedup_by_key(|d| (d.start, d.code));
    out.truncate(500);
    out
}

/// True when every member of the record is visible to us: defined in the
/// workspace, no member-declaring macros, all bases known.
fn fully_known(s: &Server, r: &R, t: &Ty, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    let Some((rec, map)) = r.record_of(t) else {
        return false;
    };
    let decl = rec.decl();
    if decl.has(flag::FORWARD) || !decl.kind.is_record() {
        return false;
    }
    if s.ix.slot(rec.id).is_none_or(|sl| sl.builtin.is_some()) {
        return false;
    }
    // Members may come from macros or a dependent base.
    let body = rec.doc.slice(decl.extent);
    if has_macro_invocation(body) {
        return false;
    }
    if !decl.tparams.is_empty() && !decl.ty.is_empty() {
        return false;
    }
    let bases_text = crate::resolve::split_top(&decl.ty, ',');
    let bases = r.bases_of(&rec, &map);
    if bases.len() != bases_text.len() {
        return false;
    }
    bases.iter().all(|b| fully_known(s, r, b, depth + 1))
}

/// An ALL_CAPS name applied like a function at member level.
fn has_macro_invocation(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_uppercase() || b[i] == b'_' {
            let start = i;
            while i < b.len()
                && (b[i].is_ascii_uppercase() || b[i].is_ascii_digit() || b[i] == b'_')
            {
                i += 1;
            }
            let word_ok =
                start == 0 || !(b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_');
            let end_ok = i >= b.len() || !(b[i].is_ascii_lowercase());
            if word_ok && end_ok && i - start >= 3 {
                let mut j = i;
                while j < b.len() && b[j] == b' ' {
                    j += 1;
                }
                if j < b.len() && (b[j] == b'(' || b[j] == b'\n' || b[j] == b'\r') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn member_checks(s: &Server, r: &R, id: u32, doc: &Rc<Doc>) -> Vec<Diag> {
    let mut out = Vec::new();
    let mut cache: HashMap<(String, u32), Option<Ty>> = HashMap::new();
    let mut known: HashMap<String, bool> = HashMap::new();
    let text = &doc.text;
    let mut seen = 0u32;
    for (i, t) in doc.toks.iter().enumerate() {
        if r.steps.get() > 150_000 {
            break;
        }
        let op = t.text(text);
        if op != "." && op != "->" {
            continue;
        }
        // Very large files: report what was checked before the budget ends.
        seen += 1;
        if seen.is_multiple_of(64) && crate::low_fuel() {
            break;
        }
        let Some(m) = doc.toks.get(i + 1).filter(|m| m.kind == K::Ident) else {
            continue;
        };
        if i == 0 {
            continue;
        }
        let prev = doc.toks[i - 1];
        // Only plain object expressions: names, calls, subscripts.
        if !(prev.kind == K::Ident || matches!(prev.text(text), ")" | "]"))
            || prev.text(text) == "this" && op == "."
        {
            continue;
        }
        let start = expr_start(doc, i);
        if start >= i {
            continue;
        }
        let a = doc.toks[start].start;
        let expr = &text[a as usize..t.start as usize];
        // Expressions using macros are not checked.
        if doc.toks[start..i]
            .iter()
            .any(|x| x.kind == K::Ident && !s.macros(r, id, x.text(text)).is_empty())
        {
            continue;
        }
        let scope = doc.scope_at(a);
        let ty = cache
            .entry((expr.to_string(), scope))
            .or_insert_with(|| {
                let loc = Loc {
                    id,
                    doc: doc.clone(),
                    off: a,
                };
                r.eval(expr, &loc)
            })
            .clone();
        let Some(ty) = ty else { continue };
        let name = m.text(text);
        if op == "." && ty.ptr > 0 && ty.name.starts_with("::") && !ty.func {
            let base = ty.deref().unwrap();
            if !r.members_named(&base.value_type(), name).0.is_empty() {
                out.push(Diag {
                    start: t.start,
                    end: t.end,
                    msg: format!(
                        "Member reference type '{}' is a pointer; did you mean to use '->'?",
                        ty.display()
                    ),
                    severity: 1,
                    code: "dot-on-pointer",
                    fix: Some((t.start, t.end, "->".into(), "Replace '.' with '->'".into())),
                });
            }
            continue;
        }
        let obj = if op == "->" {
            if ty.ptr > 0 {
                ty.deref().unwrap()
            } else {
                // `->` on a class: needs operator->.
                let vt = ty.value_type();
                let known_rec = *known
                    .entry(vt.name.clone())
                    .or_insert_with(|| fully_known(s, r, &vt, 0));
                if known_rec
                    && r.members_named(&vt, "operator->").0.is_empty()
                    && !r.members_named(&vt, name).0.is_empty()
                {
                    out.push(Diag {
                        start: t.start,
                        end: t.end,
                        msg: format!(
                            "Member reference type '{}' is not a pointer; did you mean to use '.'?",
                            vt.display()
                        ),
                        severity: 1,
                        code: "arrow-on-object",
                        fix: Some((t.start, t.end, ".".into(), "Replace '->' with '.'".into())),
                    });
                }
                continue;
            }
        } else {
            ty
        };
        if obj.ptr > 0 || !obj.name.starts_with("::") {
            continue;
        }
        let vt = obj.value_type();
        if !*known
            .entry(vt.name.clone())
            .or_insert_with(|| fully_known(s, r, &vt, 0))
        {
            continue;
        }
        if r.members_named(&vt, name).0.is_empty() && s.macros(r, id, name).is_empty() {
            out.push(Diag {
                start: m.start,
                end: m.end,
                msg: format!("No member named '{name}' in '{}'", vt.display()),
                severity: 1,
                code: "unknown-member",
                fix: None,
            });
        }
    }
    out
}

/// `void Foo::bar()` where Foo is fully known and declares no `bar`.
fn out_of_line_checks(s: &Server, r: &R, id: u32, doc: &Rc<Doc>) -> Vec<Diag> {
    let mut out = Vec::new();
    for (i, d) in doc.decls.iter().enumerate() {
        if d.qual.is_empty() || !d.kind.is_function() || !d.has(flag::DEF) {
            continue;
        }
        if i % 64 == 0 && crate::low_fuel() {
            break;
        }
        if d.kind == Kind::Constructor || d.kind == Kind::Destructor {
            continue;
        }
        let dd = D {
            doc: doc.clone(),
            id,
            idx: i as u32,
        };
        let loc = dd.loc();
        let qual = crate::server::strip_template_args(&d.qual);
        let found = r.qualified(
            &qual,
            &Loc {
                off: d.extent.0,
                ..loc
            },
        );
        let Some(rec) = found.into_iter().find(|x| x.kind().is_record()) else {
            continue;
        };
        let t = Ty::named(&format!("::{}", rec.full_name()));
        if !d.tparams.is_empty() || !rec.decl().tparams.is_empty() || !fully_known(s, r, &t, 0) {
            continue;
        }
        let name = doc.name(d);
        // Declared in the class body itself, not another out-of-line definition.
        let members: Vec<D> = r
            .in_container(&rec.full_name(), name)
            .into_iter()
            .filter(|m| m.doc.scopes[m.decl().scope as usize].kind == crate::parse::SK::Class)
            .collect();
        if members.is_empty() {
            out.push(Diag {
                start: d.name.0,
                end: d.name.1,
                msg: format!(
                    "Out-of-line definition of '{name}' does not match any declaration in '{}'",
                    rec.full_name()
                ),
                severity: 1,
                code: "no-declaration",
                fix: None,
            });
        }
    }
    out
}

/// `if (a = b)` without extra parentheses.
fn condition_checks(doc: &Doc) -> Vec<Diag> {
    let mut out = Vec::new();
    let text = &doc.text;
    for (i, t) in doc.toks.iter().enumerate() {
        if !matches!(t.text(text), "if" | "while") {
            continue;
        }
        let Some(open) = doc.toks.get(i + 1).filter(|o| o.text(text) == "(") else {
            continue;
        };
        let _ = open;
        let close = doc.pair[i + 1];
        if close == u32::MAX {
            continue;
        }
        let inner = &doc.toks[i + 2..close as usize];
        let Some(eq) = inner.iter().position(|x| x.text(text) == "=") else {
            continue;
        };
        // A declaration `if (auto x = f())` or a nested assignment.
        let lhs = &inner[..eq];
        if lhs.is_empty()
            || lhs
                .iter()
                .any(|x| matches!(x.text(text), "(" | ";" | "," | "?" | "&&" | "||"))
        {
            continue;
        }
        let adjacent_idents = lhs.windows(2).any(|w| {
            w[0].kind == K::Ident
                && (w[1].kind == K::Ident || matches!(w[1].text(text), "*" | "&" | "<"))
        });
        if adjacent_idents
            || lhs
                .iter()
                .any(|x| crate::parse::is_type_keyword(x.text(text)) || x.text(text) == "auto")
        {
            continue;
        }
        let e = inner[eq];
        out.push(Diag {
            start: e.start,
            end: e.end,
            msg: "Using the result of an assignment as a condition without parentheses".into(),
            severity: 2,
            code: "assign-in-condition",
            fix: Some((e.start, e.end, "==".into(), "Use '==' to compare".into())),
        });
    }
    out
}

// ── Includes ───────────────────────────────────────────────────────────

/// How `from` should spell an include of `target`.
pub fn include_spelling(s: &Server, from: u32, target: u32) -> Option<String> {
    let t = s.ix.slot(target)?;
    if let Some(h) = t.builtin {
        // Prefer the C++ spelling of C headers in C++ files.
        let from_cpp = s.ix.slot(from).is_some_and(|f| f.doc.cpp);
        let name = crate::stdlib::ALIASES
            .iter()
            .find(|(alias, real)| {
                *real == h && from_cpp && alias.starts_with('c') && !alias.contains('.')
            })
            .map_or(h, |(alias, _)| *alias);
        if name.starts_with("__") {
            return None;
        }
        return Some(format!("<{name}>"));
    }
    let name = t.file_name();
    let header = name
        .rsplit_once('.')
        .is_some_and(|(_, e)| matches!(e, "h" | "hpp" | "hh" | "hxx" | "h++" | "inl"));
    if !header {
        return None;
    }
    let f = s.ix.slot(from)?;
    let dir = f.dir();
    if let Some(rel) = t.key.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) {
        return Some(format!("\"{rel}\""));
    }
    for inc in &s.ix.include_dirs {
        if let Some(rel) = t
            .key
            .strip_prefix(inc.as_str())
            .and_then(|r| r.strip_prefix('/'))
        {
            return Some(format!("\"{rel}\""));
        }
    }
    // Relative path with `..`.
    let a: Vec<&str> = dir.split('/').collect();
    let b: Vec<&str> = t.key.split('/').collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if common == 0 {
        return Some(format!("\"{name}\""));
    }
    let ups = a.len() - common;
    let mut rel = "../".repeat(ups);
    rel.push_str(&b[common..].join("/"));
    Some(format!("\"{rel}\""))
}

/// Text edit inserting `#include spelled` after the last include.
pub fn include_edit(doc: &Doc, spelled: &str) -> Value {
    let line = match doc.pre.includes.last() {
        Some(inc) => doc.lines.line_of(inc.span.0) + 1,
        None => {
            // After a leading comment block, #pragma once or include guard.
            let mut l = 0;
            let count = doc.lines.count();
            while l < count {
                let t = doc.lines.text(&doc.text, l).trim();
                if t.is_empty()
                    || t.starts_with("//")
                    || t.starts_with("#pragma once")
                    || t.starts_with("/*")
                    || t.starts_with('*')
                {
                    l += 1;
                    continue;
                }
                if t.starts_with("#ifndef") || t.starts_with("#define") {
                    l += 1;
                    continue;
                }
                break;
            }
            l
        }
    };
    json!({"range": {"start": {"line": line, "character": 0}, "end": {"line": line, "character": 0}}, "newText": format!("#include {spelled}\n")})
}

// ── Code actions ───────────────────────────────────────────────────────

pub fn code_actions(s: &Server, params: &Value) -> Option<Value> {
    let uri = params["textDocument"]["uri"].as_str()?.to_string();
    let (id, doc) = s.doc(params)?;
    let ((l0, c0), (l1, c1)) = range_of(&params["range"])?;
    let a = doc.lines.offset(&doc.text, l0, c0);
    let b = doc.lines.offset(&doc.text, l1, c1);
    let mut out = Vec::new();
    // Quick fixes from diagnostics.
    for d in cached_diagnostics(s, id, &doc).iter() {
        if d.end < a || d.start > b {
            continue;
        }
        if let Some((x, y, text, title)) = d.fix.clone() {
            let diag = json!({"range": doc.lines.range(&doc.text, d.start, d.end), "message": d.msg, "severity": d.severity, "source": "C/C++"});
            out.push(json!({
                "title": title,
                "kind": "quickfix",
                "isPreferred": true,
                "diagnostics": [diag],
                "edit": {"changes": {uri.clone(): [{"range": doc.lines.range(&doc.text, x, y), "newText": text}]}},
            }));
        }
    }
    let r = s.r();
    if let Target::Syms(tok, syms) = s.target(id, &doc, a) {
        let closure = s.ix.closure(id);
        // Add an include for a name declared in a file not yet included.
        let name = tok.text(&doc.text);
        let mut candidates: Vec<D> = syms
            .iter()
            .filter(|d| !closure.contains(&d.id))
            .cloned()
            .collect();
        if syms.is_empty() {
            candidates =
                s.ix.entries(name)
                    .iter()
                    .filter_map(|e| r.d(*e))
                    .filter(|d| !closure.contains(&d.id))
                    .collect();
        }
        if syms.iter().all(|d| !closure.contains(&d.id)) {
            let mut seen = Vec::new();
            for d in candidates.iter().take(8) {
                let Some(sp) = include_spelling(s, id, d.id) else {
                    continue;
                };
                if seen.contains(&sp) {
                    continue;
                }
                seen.push(sp.clone());
                out.push(json!({
                    "title": format!("Add #include {sp}"),
                    "kind": "quickfix",
                    "edit": {"changes": {uri.clone(): [include_edit(&doc, &sp)]}},
                }));
            }
        }
        // Generate a definition for a declared function.
        if let Some(d) = syms.first()
            && d.kind().is_function()
            && d.id == id
            && d.decl().name.0 == tok.start
            && !d.decl().has(flag::DEF)
            && !d.decl().has(flag::PURE | flag::DELETED | flag::DEFAULTED)
        {
            let group = s.group(&r, d);
            let sig = crate::features::normalize_sig(&d.decl().sig);
            let has_def = group.iter().any(|g| {
                g.decl().has(flag::DEF) && crate::features::normalize_sig(&g.decl().sig) == sig
            });
            if !has_def && let Some(action) = define_action(s, id, d) {
                out.push(action);
            }
        }
        // Declare all class methods lacking definitions.
        if let Some(d) = syms.first()
            && d.kind().is_record()
            && d.id == id
            && d.decl().name.0 == tok.start
            && let Some(action) = define_all_action(s, &r, id, d)
        {
            out.push(action);
        }
    }
    Some(Value::Array(out))
}

/// The text of an out-of-line definition stub.
fn definition_text(d: &D) -> String {
    let decl = d.decl();
    let c = d.container();
    let name = d.name();
    let ps: Vec<String> = crate::resolve::params(&decl.sig)
        .into_iter()
        .map(|p| match p.text.find('=') {
            Some(i) if p.default => p.text[..i].trim_end().to_string(),
            _ => p.text.clone(),
        })
        .collect();
    let mut quals: Vec<&str> = decl
        .quals
        .split_whitespace()
        .filter(|q| !matches!(*q, "override" | "final"))
        .collect();
    quals.retain(|q| !q.is_empty());
    let mut out = String::new();
    if decl.has(flag::TEMPLATE) && !decl.tparams.is_empty() {
        out.push_str(&format!("template <{}>\n", decl.tparams));
    }
    if !decl.ty.is_empty() && d.kind() != Kind::Constructor && d.kind() != Kind::Destructor {
        let ret = decl
            .ty
            .trim_start_matches("static ")
            .trim_start_matches("virtual ")
            .trim_start_matches("inline ")
            .trim_start_matches("explicit ");
        out.push_str(ret);
        out.push(' ');
    }
    if !c.is_empty() && d.doc.scopes[decl.scope as usize].kind == crate::parse::SK::Class {
        // Only the class part; the namespace is opened by the target file.
        let class_part = c.rsplit("::").next().unwrap_or(&c);
        out.push_str(class_part);
        out.push_str("::");
    }
    out.push_str(name);
    out.push_str(&format!("({})", ps.join(", ")));
    if !quals.is_empty() {
        out.push(' ');
        out.push_str(&quals.join(" "));
    }
    let body = if decl.ty.trim() == "void"
        || decl.ty.is_empty()
        || matches!(d.kind(), Kind::Constructor | Kind::Destructor)
    {
        "{\n}\n".to_string()
    } else {
        "{\n    return {};\n}\n".to_string()
    };
    out.push('\n');
    out.push_str(&body);
    out
}

fn define_target(s: &Server, id: u32, d: &D) -> (u32, Rc<Doc>, u32) {
    // Prefer the source file next to the header.
    if let Some(src) = s.ix.counterpart(id)
        && s.ix.slot(src).is_some_and(|sl| {
            !matches!(
                sl.file_name().rsplit('.').next(),
                Some("h" | "hpp" | "hh" | "hxx")
            )
        })
        && let Some(doc) = s.ix.full(src)
    {
        let end = doc.text.len() as u32;
        return (src, doc, end);
    }
    // Otherwise after the enclosing class.
    let doc = d.doc.clone();
    let mut sc = d.decl().scope;
    let mut end = d.decl().extent.1;
    while sc != NONE {
        let scope = &doc.scopes[sc as usize];
        if scope.kind == crate::parse::SK::Class {
            end = scope.end;
            // Past the `;` closing the class.
            let rest = &doc.text[end as usize..];
            if let Some(p) = rest.find(';')
                && rest[..p].trim().is_empty()
            {
                end += p as u32 + 1;
            }
        }
        sc = scope.parent;
        if scope.kind == crate::parse::SK::Namespace {
            break;
        }
    }
    (id, doc, end)
}

fn define_action(s: &Server, id: u32, d: &D) -> Option<Value> {
    let (tid, tdoc, end) = define_target(s, id, d);
    let uri = s.ix.slot(tid)?.uri.clone();
    let (line, ch) = tdoc.lines.position(&tdoc.text, end);
    let lead = if tdoc.text.ends_with('\n') || end < tdoc.text.len() as u32 {
        "\n"
    } else {
        "\n\n"
    };
    let text = format!("{lead}{}", definition_text(d));
    Some(json!({
        "title": format!("Generate definition of '{}'", d.name()),
        "kind": "refactor",
        "edit": {"changes": {uri: [{"range": {"start": {"line": line, "character": ch}, "end": {"line": line, "character": ch}}, "newText": text}]}},
    }))
}

fn define_all_action(s: &Server, r: &R, id: u32, rec: &D) -> Option<Value> {
    let full = rec.full_name();
    let mut missing = Vec::new();
    for &e in s.ix.members.get(full.as_str())? {
        let Some(m) = r.d(e) else { continue };
        let decl = m.decl();
        if !m.kind().is_function()
            || decl.has(flag::DEF)
            || decl.has(flag::PURE | flag::DELETED | flag::DEFAULTED)
            || m.id != id
        {
            continue;
        }
        let sig = crate::features::normalize_sig(&decl.sig);
        let has_def = s.group(r, &m).iter().any(|g| {
            g.decl().has(flag::DEF) && crate::features::normalize_sig(&g.decl().sig) == sig
        });
        if !has_def {
            missing.push(m);
        }
    }
    if missing.len() < 2 {
        return None;
    }
    let (tid, tdoc, end) = define_target(s, id, &missing[0]);
    let uri = s.ix.slot(tid)?.uri.clone();
    let (line, ch) = tdoc.lines.position(&tdoc.text, end);
    let mut text = String::new();
    for m in &missing {
        text.push('\n');
        text.push_str(&definition_text(m));
    }
    Some(json!({
        "title": format!("Generate {} missing definitions of '{}'", missing.len(), rec.name()),
        "kind": "refactor",
        "edit": {"changes": {uri: [{"range": {"start": {"line": line, "character": ch}, "end": {"line": line, "character": ch}}, "newText": text}]}},
    }))
}

#[allow(dead_code)]
fn unused(_: &Map) {}
