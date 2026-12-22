//! Navigation, hover, references, symbols and structure requests.
use crate::fast::{HashMap, HashSet};
use crate::index::Entry;
use crate::lex::K;
use crate::parse::{Doc, Kind, NONE, SK, flag};
use crate::resolve::{D, Loc, Map, R, params};
use crate::server::{Key, Server, Target, key_of};
use crate::types::Ty;
use serde_json::{Value, json};
use std::rc::Rc;
use vtcode_extension_api::language::Look;

/// Bytes that may be parsed on demand while answering one request.
pub const PARSE_BUDGET: usize = 24 << 20;

pub fn dispatch(s: &Server, method: &str, params: &Value) -> Option<Value> {
    match method {
        "textDocument/hover" => hover(s, params),
        "textDocument/definition" => definition(s, params, false),
        "textDocument/declaration" => definition(s, params, true),
        "textDocument/typeDefinition" => type_definition(s, params),
        "textDocument/implementation" => implementation(s, params),
        "textDocument/references" => {
            let include = params["context"]["includeDeclaration"]
                .as_bool()
                .unwrap_or(true);
            references_request(s, params, include)
        }
        "textDocument/documentHighlight" => highlight(s, params),
        "textDocument/prepareRename" => prepare_rename(s, params),
        "textDocument/rename" => rename(s, params),
        "textDocument/documentSymbol" => document_symbols(s, params),
        "workspace/symbol" => Some(workspace_symbols(s, params["query"].as_str().unwrap_or(""))),
        "textDocument/foldingRange" => folding(s, params),
        "textDocument/selectionRange" => selection_ranges(s, params),
        "textDocument/documentLink" => links(s, params),
        "textDocument/prepareCallHierarchy" => prepare_call_hierarchy(s, params),
        "callHierarchy/incomingCalls" => incoming_calls(s, params),
        "callHierarchy/outgoingCalls" => outgoing_calls(s, params),
        "textDocument/prepareTypeHierarchy" => prepare_type_hierarchy(s, params),
        "typeHierarchy/supertypes" => supertypes(s, params),
        "typeHierarchy/subtypes" => subtypes(s, params),
        "textDocument/completion" => crate::complete::completion(s, params),
        "textDocument/signatureHelp" => crate::complete::signature_help(s, params),
        "textDocument/semanticTokens/full" => crate::semantic::tokens(s, params),
        "textDocument/inlayHint" => crate::semantic::inlay_hints(s, params),
        "textDocument/codeAction" => crate::check::code_actions(s, params),
        "textDocument/diagnostic" => crate::check::diagnostic_report(s, params),
        "vtcode/sidebar" | "vtcode/inspect" => crate::views::view(s, method, params),
        _ => None,
    }
}

// ── Formatting declarations ────────────────────────────────────────────

fn short_type(t: &Ty) -> String {
    t.display()
}

/// A one-line C++ rendering of a declaration.
pub fn signature(r: &R, d: &D, map: &Map) -> String {
    let decl = d.decl();
    let doc = &d.doc;
    let name = d.name();
    let mut out = String::new();
    if decl.has(flag::TEMPLATE) && !decl.tparams.is_empty() {
        out.push_str(&format!("template <{}>\n", decl.tparams));
    }
    let qual_name = {
        let c = d.container();
        if c.is_empty()
            || doc.is_local(decl)
            || decl.kind == Kind::Parameter
            || decl.kind == Kind::TemplateParam
        {
            name.to_string()
        } else {
            format!("{c}::{name}")
        }
    };
    match decl.kind {
        k if k.is_function() => {
            if decl.has(flag::STATIC) && k == Kind::Method {
                out.push_str("static ");
            }
            if decl.has(flag::VIRTUAL) {
                out.push_str("virtual ");
            }
            if decl.has(flag::CONSTEXPR) {
                out.push_str("constexpr ");
            }
            if decl.has(flag::EXPLICIT) {
                out.push_str("explicit ");
            }
            if !decl.ty.is_empty() && k != Kind::Constructor && k != Kind::Destructor {
                let ret = Ty::parse(&decl.ty);
                let shown = if map.is_empty() {
                    decl.ty.to_string()
                } else {
                    short_type(&ret.subst(map))
                };
                out.push_str(&shown);
                out.push(' ');
            }
            out.push_str(&qual_name);
            let sig = if map.is_empty() {
                decl.sig.to_string()
            } else {
                let ps: Vec<String> = params(&decl.sig)
                    .into_iter()
                    .map(|p| {
                        let t = Ty::parse(&p.ty);
                        let shown = if t.is_unknown() {
                            p.ty.clone()
                        } else {
                            short_type(&t.subst(map))
                        };
                        if p.name.is_empty() {
                            shown
                        } else {
                            format!("{shown} {}", p.name)
                        }
                    })
                    .collect();
                format!("({})", ps.join(", "))
            };
            out.push_str(&sig);
            if !decl.quals.is_empty() {
                out.push(' ');
                out.push_str(&decl.quals);
            }
            if decl.has(flag::PURE) {
                out.push_str(" = 0");
            }
            if decl.has(flag::DELETED) {
                out.push_str(" = delete");
            }
            if decl.has(flag::DEFAULTED) {
                out.push_str(" = default");
            }
        }
        Kind::Class | Kind::Struct | Kind::Union => {
            out.push_str(decl.kind.label());
            out.push(' ');
            out.push_str(&qual_name);
            if !decl.ty.is_empty() {
                out.push_str(" : ");
                out.push_str(&decl.ty);
            }
        }
        Kind::Enum => {
            out.push_str(if decl.has(flag::SCOPED) {
                "enum class "
            } else {
                "enum "
            });
            out.push_str(&qual_name);
            if !decl.ty.is_empty() {
                out.push_str(" : ");
                out.push_str(&decl.ty);
            }
        }
        Kind::Enumerator => {
            out.push_str(&qual_name);
            if let Some(v) = enumerator_value(d) {
                out.push_str(&format!(" = {v}"));
            }
        }
        Kind::Typedef => out.push_str(&format!("typedef {} {}", decl.ty, qual_name)),
        Kind::Alias => out.push_str(&format!("using {} = {}", qual_name, decl.ty)),
        Kind::Using => out.push_str(&format!("using {}", decl.ty)),
        Kind::Namespace => out.push_str(&format!("namespace {qual_name}")),
        Kind::NamespaceAlias => out.push_str(&format!("namespace {name} = {}", decl.ty)),
        Kind::Concept => out.push_str(&format!("concept {qual_name}")),
        Kind::TemplateParam => out.push_str(&format!("template parameter {name}")),
        Kind::Macro => {
            let m = doc.pre.macros.iter().find(|m| m.name.0 == decl.name.0);
            out.push_str("#define ");
            out.push_str(name);
            if let Some(m) = m {
                if let Some(ps) = &m.params {
                    let mut ps = ps.clone();
                    if m.variadic {
                        ps.push("...".into());
                    }
                    out.push_str(&format!("({})", ps.join(", ")));
                }
                let toks = &doc.pp[m.body.clone()];
                if let (Some(a), Some(b)) = (toks.first(), toks.last()) {
                    // The body as written, with line continuations joined.
                    let raw = &doc.text[a.start as usize..b.end as usize];
                    let body: String = raw
                        .split("\\\n")
                        .flat_map(|l| l.split("\\\r\n"))
                        .map(str::trim)
                        .collect::<Vec<_>>()
                        .join(" ");
                    out.push(' ');
                    out.push_str(&body.chars().take(400).collect::<String>());
                }
            }
        }
        _ => {
            // Values.
            if decl.has(flag::STATIC) && decl.kind == Kind::Field {
                out.push_str("static ");
            }
            if decl.has(flag::CONSTEXPR) {
                out.push_str("constexpr ");
            }
            let declared = decl.ty.to_string();
            let shown = if declared.contains("auto") || decl.has(flag::BINDING) {
                let t = r.type_of(d, map);
                if t.is_unknown() {
                    declared
                } else {
                    short_type(&t)
                }
            } else if !map.is_empty() {
                short_type(&Ty::parse(&declared).subst(map))
            } else {
                declared
            };
            out.push_str(&shown);
            out.push(' ');
            out.push_str(&qual_name);
            if (decl.has(flag::CONSTEXPR)
                || shown.starts_with("const ")
                || decl.kind == Kind::Variable)
                && decl.init.1 > decl.init.0
            {
                let init = doc.slice(decl.init);
                if init.len() <= 80 && !init.contains('\n') && !decl.has(flag::RANGE_FOR) {
                    out.push_str(" = ");
                    out.push_str(init.trim_start_matches('='));
                }
            }
        }
    }
    out
}

/// Value of an enumerator, counting from the previous explicit one.
pub fn enumerator_value(d: &D) -> Option<i64> {
    let doc = &d.doc;
    let decl = d.decl();
    let scope = &doc.scopes[decl.scope as usize];
    let mut value: i64 = -1;
    for &i in &scope.decls {
        let e = &doc.decls[i as usize];
        if e.kind != Kind::Enumerator {
            continue;
        }
        if e.init.1 > e.init.0 {
            let text = doc.slice(e.init).trim().trim_start_matches('=').trim();
            value = eval_const(doc, text, scope)?;
        } else {
            value += 1;
        }
        if e.name.0 == decl.name.0 {
            return Some(value);
        }
    }
    None
}

/// Integer constant: literals, previous enumerators and simple operators.
fn eval_const(doc: &Doc, text: &str, scope: &crate::parse::Scope) -> Option<i64> {
    if let Some(v) = crate::pp::parse_int(text) {
        return Some(v);
    }
    // `1 << 3`, `A | B`, `-1`
    let toks = crate::lex::lex(text).toks;
    let mut vals: Vec<i64> = Vec::new();
    let mut ops: Vec<&str> = Vec::new();
    let mut neg = false;
    for t in &toks {
        let s = t.text(text);
        match t.kind {
            K::Number => {
                let v = crate::pp::parse_int(s)?;
                vals.push(if neg { -v } else { v });
                neg = false;
            }
            K::Ident => {
                let e = scope
                    .decls
                    .iter()
                    .map(|&i| &doc.decls[i as usize])
                    .find(|e| doc.name(e) == s)?;
                let et = doc.slice(e.init).trim().trim_start_matches('=').trim();
                let v = crate::pp::parse_int(et)?;
                vals.push(if neg { -v } else { v });
                neg = false;
            }
            _ => match s {
                "-" if vals.len() == ops.len() => neg = true,
                "(" | ")" | "+" => {}
                "<<" | ">>" | "|" | "&" | "-" | "*" => ops.push(s),
                _ => return None,
            },
        }
    }
    let mut acc = *vals.first()?;
    for (op, v) in ops.iter().zip(vals.iter().skip(1)) {
        acc = match *op {
            "<<" => acc.checked_shl(*v as u32)?,
            ">>" => acc >> v,
            "|" => acc | v,
            "&" => acc & v,
            "-" => acc - v,
            "*" => acc * v,
            _ => return None,
        };
    }
    Some(acc)
}

fn where_declared(s: &Server, d: &D) -> String {
    let Some(slot) = s.ix.slot(d.id) else {
        return String::new();
    };
    if let Some(h) = slot.builtin {
        return format!("<{h}>");
    }
    let (line, _) = d.doc.lines.position(&d.doc.text, d.decl().name.0);
    format!("{}:{}", slot.display_name(), line + 1)
}

fn container_line(d: &D) -> Option<String> {
    let decl = d.decl();
    if d.doc.is_local(decl) {
        return match decl.kind {
            Kind::Parameter => Some("// Parameter".into()),
            _ => Some("// Local".into()),
        };
    }
    let c = d.container();
    if c.is_empty() {
        return None;
    }
    Some(format!("// In {c}"))
}

pub fn hover_markdown(s: &Server, r: &R, d: &D, map: &Map, use_type: Option<&Ty>) -> String {
    let mut md = String::from("```cpp\n");
    if let Some(c) = container_line(d) {
        md.push_str(&c);
        md.push('\n');
    }
    md.push_str(&signature(r, d, map));
    md.push_str("\n```\n");
    let decl = d.decl();
    if let Some(t) = use_type
        && !t.is_unknown()
    {
        md.push_str(&format!("\nType: `{}`\n", t.display()));
    }
    // Typedefs show what they expand to.
    if matches!(decl.kind, Kind::Typedef | Kind::Alias) {
        let t = r.canon(&Ty::parse(&decl.ty), &d.loc(), map);
        let shown = t.display();
        if !t.is_unknown() && shown.replace(' ', "") != decl.ty.replace(' ', "") {
            md.push_str(&format!("\nResolves to `{shown}`\n"));
        }
    }
    if decl.kind.is_record() {
        let full = d.full_name();
        let members = s.ix.members_of(full.as_str()).count();
        if members > 0 {
            md.push_str(&format!("\n{members} members\n"));
        }
    }
    let doc_comment = d.doc.doc_comment(decl).or_else(|| {
        // The other declaration of the same function may carry the comment.
        let group = s.group(r, d);
        group.iter().find_map(|o| o.doc.doc_comment(o.decl()))
    });
    if let Some(c) = doc_comment {
        md.push_str("\n---\n");
        md.push_str(&c);
        md.push('\n');
    }
    if !d.doc.is_local(decl) {
        md.push_str(&format!("\n*{}*", where_declared(s, d)));
    }
    md
}

fn number_hover(text: &str) -> Option<String> {
    let v = crate::pp::parse_int(text)?;
    let mut md = format!(
        "```\n{text}\n```\n\n| | |\n|---|---|\n| Decimal | {v} |\n| Hex | 0x{:X} |\n",
        v
    );
    if v >= 0 {
        md.push_str(&format!("| Binary | 0b{:b} |\n", v));
        if (0x20..0x7f).contains(&v) {
            md.push_str(&format!("| Char | '{}' |\n", v as u8 as char));
        }
    }
    Some(md)
}

fn hover(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    match s.target(id, &doc, off) {
        Target::Include(i) => {
            let inc = &doc.pre.includes[i];
            let target = s.ix.includes(id).get(i).copied().flatten();
            let md = match target.and_then(|t| s.ix.slot(t)) {
                Some(slot) if slot.builtin.is_some() => {
                    format!("`<{}>`: standard library header", inc.path)
                }
                Some(slot) => {
                    let path = crate::index::path_key(&slot.uri);
                    format!("`{}`\n\n{} declarations", path, slot.doc.decls.len())
                }
                None => format!("`{}` was not found in the workspace", inc.path),
            };
            Some(json!({"contents": {"kind": "markdown", "value": md},
                "range": doc.lines.range(&doc.text, inc.span.0, inc.span.1)}))
        }
        Target::Number(tok) => {
            let md = number_hover(tok.text(&doc.text))?;
            Some(json!({"contents": {"kind": "markdown", "value": md},
                "range": doc.lines.range(&doc.text, tok.start, tok.end)}))
        }
        Target::Syms(tok, syms) => {
            let d = syms.first()?;
            // A member reached through an object shows its instantiated types.
            let (map, use_type) = member_context(s, &r, id, &doc, tok, d);
            let mut md = hover_markdown(s, &r, d, &map, use_type.as_ref());
            if syms.len() > 1 && d.kind().is_function() {
                let n = syms.iter().filter(|x| x.kind().is_function()).count();
                if n > 1 {
                    md.push_str(&format!("\n\n+{} overloads", n - 1));
                }
            }
            if d.kind() == Kind::Macro
                && let Some(exp) = crate::expand::expand_at(s, id, &doc, tok)
            {
                md.push_str(&format!("\n\nExpands to:\n```cpp\n{exp}\n```"));
            }
            Some(json!({"contents": {"kind": "markdown", "value": md},
                "range": doc.lines.range(&doc.text, tok.start, tok.end)}))
        }
        Target::None => None,
    }
}

/// Template binding of the object a member is accessed through, and the
/// value's instantiated type.
fn member_context(
    s: &Server,
    r: &R,
    id: u32,
    doc: &Rc<Doc>,
    tok: crate::lex::Tok,
    d: &D,
) -> (Map, Option<Ty>) {
    let Some(ti) = doc.tok_index(tok.start) else {
        return (Map::default(), None);
    };
    let prev = if ti > 0 {
        doc.toks[ti - 1].text(&doc.text)
    } else {
        ""
    };
    if matches!(prev, "." | "->") {
        let start = crate::server::expr_start(doc, ti - 1);
        let a = doc.toks[start].start;
        let text = &doc.text[a as usize..doc.toks[ti - 1].start as usize];
        let loc = Loc {
            id,
            doc: doc.clone(),
            off: a,
        };
        if let Some(mut t) = r.eval(text, &loc) {
            if prev == "->" {
                t = t.deref().unwrap_or_else(|| {
                    r.call_member(&t.value_type(), "operator->", 0)
                        .and_then(|p| p.deref())
                        .unwrap_or_default()
                });
            }
            let (_, map) = r.members_named(&t.value_type(), d.name());
            let ty = if d.kind().is_value() {
                Some(r.type_of(d, &map))
            } else {
                None
            };
            return (map, ty);
        }
    }
    let _ = s;
    let decl = d.decl();
    if d.kind().is_value() && (decl.ty.contains("auto") || decl.has(flag::BINDING)) {
        return (Map::default(), None);
    }
    if d.kind().is_value() && !decl.ty.is_empty() {
        let t = r.type_of(d, &Map::default());
        let shown = t.display();
        if shown.replace(' ', "") != decl.ty.replace(' ', "")
            && t.name.starts_with("::")
            && t.display() != d.decl().ty.as_ref()
        {
            // Show what a typedef'd declared type resolves to.
            let declared = Ty::parse(&decl.ty);
            if declared.name.trim_start_matches("::") != t.name.trim_start_matches("::") {
                return (Map::default(), Some(t));
            }
        }
    }
    (Map::default(), None)
}

// ── Navigation ─────────────────────────────────────────────────────────

fn locations(s: &Server, ds: &[D]) -> Value {
    let mut seen = HashSet::default();
    let v: Vec<Value> = ds
        .iter()
        .filter(|d| seen.insert(d.entry()))
        .filter_map(|d| s.location_of(d))
        .collect();
    Value::Array(v)
}

pub fn is_definition(d: &D) -> bool {
    let decl = d.decl();
    match decl.kind {
        k if k.is_record() || k == Kind::Enum => !decl.has(flag::FORWARD),
        k if k.is_function() => decl.has(flag::DEF),
        Kind::Variable => !decl.has(flag::EXTERN),
        _ => true,
    }
}

fn definition(s: &Server, params: &Value, declaration: bool) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    match s.target(id, &doc, off) {
        Target::Include(i) => {
            let t = s.ix.includes(id).get(i).copied().flatten()?;
            let slot = s.ix.slot(t)?;
            if slot.builtin.is_some() {
                return None;
            }
            Some(
                json!([{"uri": slot.uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}}]),
            )
        }
        Target::Syms(tok, syms) => {
            if syms.is_empty() {
                return None;
            }
            let at_decl = doc.decl_index_at(tok.start).is_some();
            let mut group: Vec<D> = Vec::new();
            for d in &syms {
                for g in s.group(&r, d) {
                    if !group.iter().any(|x| x.same(&g)) {
                        group.push(g);
                    }
                }
            }
            // A class name means the class, not its constructors.
            if syms
                .iter()
                .all(|d| d.kind().is_record() || d.kind() == Kind::Enum)
            {
                group.retain(|g| g.kind().is_record() || g.kind() == Kind::Enum);
            }
            // Keep overloads with a matching signature together.
            if let Some(first) = syms.first()
                && first.kind().is_function()
                && syms.len() == 1
            {
                let sig = normalize_sig(&first.decl().sig);
                let same: Vec<D> = group
                    .iter()
                    .filter(|g| normalize_sig(&g.decl().sig) == sig)
                    .cloned()
                    .collect();
                if !same.is_empty() {
                    group = same;
                }
            }
            let defs: Vec<D> = group.iter().filter(|d| is_definition(d)).cloned().collect();
            let decls: Vec<D> = group
                .iter()
                .filter(|d| !is_definition(d))
                .cloned()
                .collect();
            let here = |d: &D| d.id == id && d.decl().name.0 == tok.start;
            let pick: Vec<D> = if at_decl {
                // Toggle between declaration and definition.
                let on_def = defs.iter().any(here);
                let other: Vec<D> = if on_def { decls.clone() } else { defs.clone() };
                if other.is_empty() {
                    group.iter().filter(|d| !here(d)).cloned().collect()
                } else {
                    other
                }
            } else if declaration {
                if decls.is_empty() { defs } else { decls }
            } else if defs.is_empty() {
                decls
            } else {
                defs
            };
            let pick = if pick.is_empty() { syms } else { pick };
            Some(locations(s, &pick))
        }
        _ => None,
    }
}

pub fn normalize_sig(sig: &str) -> String {
    params(sig)
        .into_iter()
        .map(|p| p.ty.replace(' ', ""))
        .collect::<Vec<_>>()
        .join(",")
}

fn type_definition(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let Target::Syms(tok, syms) = s.target(id, &doc, off) else {
        return None;
    };
    let d = syms.first()?;
    let (map, use_type) = member_context(s, &r, id, &doc, tok, d);
    let mut t = use_type.unwrap_or_else(|| r.type_of(d, &map));
    while t.ptr > 0 {
        t = t.deref().unwrap();
    }
    let mut out = Vec::new();
    if let Some(rec) = r.record(t.name.trim_start_matches("::")) {
        out.push(rec);
    }
    // Template arguments: `std::vector<Point>` → also Point.
    for a in &t.args {
        if let Some(rec) = r.record(a.name.trim_start_matches("::")) {
            out.push(rec);
        }
    }
    Some(locations(s, &out))
}

fn implementation(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let Target::Syms(_, syms) = s.target(id, &doc, off) else {
        return None;
    };
    let d = syms.first()?;
    let derived = s.derived();
    let mut out: Vec<D> = Vec::new();
    if d.kind().is_record() {
        let mut stack = vec![d.full_name()];
        let mut seen = HashSet::default();
        while let Some(full) = stack.pop() {
            if !seen.insert(full.clone()) {
                continue;
            }
            for e in derived.get(&full).into_iter().flatten() {
                if let Some(dd) = r.d(*e) {
                    stack.push(dd.full_name());
                    out.push(dd);
                }
            }
        }
    } else if d.kind().is_function() {
        // Overrides in derived classes, or the definition.
        let class = d.container();
        let mut stack = vec![class];
        let mut seen = HashSet::default();
        let sig = normalize_sig(&d.decl().sig);
        while let Some(full) = stack.pop() {
            if !seen.insert(full.clone()) {
                continue;
            }
            for e in derived.get(&full).into_iter().flatten() {
                let Some(dd) = r.d(*e) else { continue };
                let dn = dd.full_name();
                for m in r.in_container(&dn, d.name()) {
                    if m.kind().is_function() && normalize_sig(&m.decl().sig) == sig {
                        let defs: Vec<D> =
                            s.group(&r, &m).into_iter().filter(is_definition).collect();
                        if defs.is_empty() {
                            out.push(m);
                        } else {
                            out.extend(defs);
                        }
                    }
                }
                stack.push(dn);
            }
        }
        if out.is_empty() {
            out = s.group(&r, d).into_iter().filter(is_definition).collect();
        }
    }
    Some(locations(s, &out))
}

// ── References ─────────────────────────────────────────────────────────

pub struct Ref {
    pub id: u32,
    pub start: u32,
    pub end: u32,
    pub decl: bool,
    /// Assigned, incremented or decremented here.
    pub write: bool,
}

/// Whether token `i` is assigned, incremented or decremented.
pub fn is_write_tok(doc: &Doc, i: usize) -> bool {
    let next = doc.toks.get(i + 1).map_or("", |t| t.text(&doc.text));
    let prev = if i > 0 {
        doc.toks[i - 1].text(&doc.text)
    } else {
        ""
    };
    matches!(
        next,
        "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "|=" | "&=" | "^=" | "<<=" | ">>=" | "++" | "--"
    ) || matches!(prev, "++" | "--")
}

/// Every occurrence of the symbols `syms` (by key).
pub fn find_references(
    s: &Server,
    r: &R,
    origin: u32,
    syms: &[D],
    include_decl: bool,
) -> (Vec<Ref>, bool) {
    let mut keys: HashSet<Key> = HashSet::default();
    let mut name = String::new();
    for d in syms {
        keys.insert(key_of(d));
        name = d.name().to_string();
        // Constructors and destructors are references to their class.
        if d.kind().is_record() {
            keys.insert(Key::Global('t', d.full_name()));
        }
    }
    let name = name.trim_start_matches('~').to_string();
    if name.is_empty() {
        return (Vec::new(), false);
    }
    let local_only = keys.iter().all(|k| matches!(k, Key::Local(..)));
    if !local_only {
        s.ix.look_also_from(syms.iter().map(|d| d.id));
    }
    let is_macro = syms.iter().any(|d| d.kind() == Kind::Macro);
    // Every indexed declaration of this name is the target: plain token
    // matches are enough unless a file declares a local of the same name.
    let unique = !local_only
        && s.ix.entries(&name).all(|e| {
            r.d(*e).is_some_and(|d| {
                keys.contains(&key_of(&d))
                    || d.kind().is_function() && d.kind() == Kind::Constructor
            })
        });
    let mut docs: Vec<u32> = if local_only {
        keys.iter()
            .filter_map(|k| match k {
                Key::Local(id, _) => Some(*id),
                _ => None,
            })
            .collect::<HashSet<u32>>()
            .into_iter()
            .collect()
    } else {
        s.ix.workspace_docs()
            .filter(|(_, slot)| slot.doc.uses_ident(&name))
            .map(|(i, _)| i)
            .collect()
    };
    // The origin first, so a cut-off search still covers it.
    docs.sort_by_key(|&d| (d != origin, d));
    let mut out = Vec::new();
    let mut partial = false;
    let mut resolved = 0u32;
    'docs: for did in docs {
        if s.ix.budget.get() > PARSE_BUDGET || crate::low_fuel() {
            partial = true;
            break;
        }
        let Some(doc) = s.ix.full(did) else { continue };
        let has_local = doc
            .decls
            .iter()
            .any(|d| doc.is_local(d) && doc.name(d) == name);
        let fast = unique && !has_local;
        // Plain uses in the same class or namespace resolve alike: look the
        // name up once per such scope. Common type names have thousands of uses.
        let mut by_scope: HashMap<u32, bool> = HashMap::default();
        for (ti, t) in doc.toks.iter().enumerate() {
            if t.kind != K::Ident || t.text(&doc.text) != name {
                continue;
            }
            let is_decl = doc.decl_index_at(t.start).is_some();
            if is_decl && !include_decl {
                continue;
            }
            let hit = if fast {
                // Destructor names and constructor calls are references to
                // the class; other member accesses are only ambiguous when
                // other declarations exist, which `unique` excludes.
                true
            } else {
                let shared = (!is_decl && plain_use(&doc, ti))
                    .then(|| lookup_scope(&doc, doc.scope_at(t.start), &name))
                    .flatten();
                if let Some(hit) = shared.and_then(|sc| by_scope.get(&sc)) {
                    *hit
                } else {
                    // One file can hold thousands of uses of a common name.
                    resolved += 1;
                    if resolved.is_multiple_of(32) && crate::low_fuel() {
                        partial = true;
                        break 'docs;
                    }
                    let found = s.resolve(r, did, &doc, *t);
                    let hit = found.iter().any(|d| {
                        keys.contains(&key_of(d))
                            || (d.kind() == Kind::Constructor
                                && keys.contains(&Key::Global('t', d.container())))
                    });
                    if let Some(sc) = shared {
                        by_scope.insert(sc, hit);
                    }
                    hit
                }
            };
            if hit {
                out.push(Ref {
                    id: did,
                    start: t.start,
                    end: t.end,
                    decl: is_decl,
                    write: !is_decl && is_write_tok(&doc, ti),
                });
            }
        }
        if is_macro || !local_only {
            // Directive tokens: `#ifdef NAME`, macro bodies.
            for t in &doc.pp {
                if t.kind == K::Ident && t.text(&doc.text) == name {
                    let is_decl = doc.decl_index_at(t.start).is_some();
                    if is_decl && !include_decl {
                        continue;
                    }
                    if is_macro
                        || doc.decl_index_at(t.start).is_some_and(|i| {
                            keys.contains(&key_of(&D {
                                doc: doc.clone(),
                                id: did,
                                idx: i,
                            }))
                        })
                    {
                        out.push(Ref {
                            id: did,
                            start: t.start,
                            end: t.end,
                            decl: is_decl,
                            write: false,
                        });
                    }
                }
            }
        }
    }
    out.sort_by_key(|r| (r.id != origin, r.id, r.start));
    out.dedup_by_key(|r| (r.id, r.start));
    (out, partial)
}

/// An unqualified use that is not a member access or a member initializer.
fn plain_use(doc: &Doc, ti: usize) -> bool {
    let prev = if ti > 0 {
        doc.toks[ti - 1].text(&doc.text)
    } else {
        ""
    };
    let next = doc.toks.get(ti + 1).map_or("", |t| t.text(&doc.text));
    !matches!(prev, "." | "->" | "::" | ".*" | "->*" | "~")
        && !(matches!(next, "(" | "{") && matches!(prev, ":" | ","))
}

/// The class or namespace scope where unqualified lookup of `name` from
/// `scope` leaves the function bodies, if nothing local can intervene.
fn lookup_scope(doc: &Doc, mut scope: u32, name: &str) -> Option<u32> {
    while scope != NONE {
        let sc = &doc.scopes[scope as usize];
        match sc.kind {
            SK::File | SK::Namespace | SK::Class | SK::Enum => return Some(scope),
            _ => {
                if !sc.usings.is_empty()
                    || sc
                        .decls
                        .iter()
                        .any(|&i| doc.name(&doc.decls[i as usize]) == name)
                {
                    return None;
                }
                // Out-of-line members also see their class.
                if sc.kind == SK::Function
                    && sc.owner != NONE
                    && !doc.decls[sc.owner as usize].qual.is_empty()
                {
                    return Some(scope);
                }
            }
        }
        scope = sc.parent;
    }
    // The global scope.
    Some(NONE)
}

fn references_request(s: &Server, params: &Value, include_decl: bool) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let Target::Syms(_, syms) = s.target(id, &doc, off) else {
        return None;
    };
    if syms.is_empty() {
        return None;
    }
    let (refs, _) = find_references(s, &r, id, &syms, include_decl);
    Some(Value::Array(
        refs.iter()
            .filter_map(|x| s.location(x.id, x.start, x.end))
            .collect(),
    ))
}

fn highlight(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let Target::Syms(tok, syms) = s.target(id, &doc, off) else {
        return None;
    };
    if syms.is_empty() {
        // Unresolved: highlight the same spelling.
        let name = tok.text(&doc.text);
        let v: Vec<Value> = doc
            .toks
            .iter()
            .filter(|t| t.kind == K::Ident && t.text(&doc.text) == name)
            .map(|t| json!({"range": doc.lines.range(&doc.text, t.start, t.end), "kind": 1}))
            .collect();
        return Some(Value::Array(v));
    }
    let mut keys: HashSet<Key> = syms.iter().map(key_of).collect();
    for d in &syms {
        if d.kind().is_record() {
            keys.insert(Key::Global('t', d.full_name()));
        }
    }
    let name = tok.text(&doc.text).to_string();
    let mut v = Vec::new();
    for t in doc.toks.iter().chain(doc.pp.iter()) {
        if t.kind != K::Ident || t.text(&doc.text) != name {
            continue;
        }
        let found = if doc.is_pp_tok(t.start) {
            s.macros(&r, id, &name)
        } else {
            s.resolve(&r, id, &doc, *t)
        };
        if found.iter().any(|d| keys.contains(&key_of(d))) {
            let write = doc.decl_index_at(t.start).is_some() || is_write(&doc, t.start);
            v.push(json!({"range": doc.lines.range(&doc.text, t.start, t.end), "kind": if write { 3 } else { 2 }}));
        }
    }
    Some(Value::Array(v))
}

fn is_write(doc: &Doc, start: u32) -> bool {
    let Some(i) = doc.tok_index(start) else {
        return false;
    };
    let next = doc.toks.get(i + 1).map_or("", |t| t.text(&doc.text));
    let prev = if i > 0 {
        doc.toks[i - 1].text(&doc.text)
    } else {
        ""
    };
    matches!(
        next,
        "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "|=" | "&=" | "^=" | "<<=" | ">>=" | "++" | "--"
    ) || matches!(prev, "++" | "--")
}

fn rename_target(s: &Server, params: &Value) -> Option<(u32, Rc<Doc>, crate::lex::Tok, Vec<D>)> {
    let (id, doc, off) = s.at(params)?;
    let Target::Syms(tok, syms) = s.target(id, &doc, off) else {
        return None;
    };
    if syms.is_empty() {
        return None;
    }
    // Standard library names cannot be renamed.
    if syms
        .iter()
        .any(|d| s.ix.slot(d.id).is_some_and(|sl| sl.builtin.is_some()))
    {
        return None;
    }
    Some((id, doc, tok, syms))
}

fn prepare_rename(s: &Server, params: &Value) -> Option<Value> {
    let (_, doc, tok, _) = rename_target(s, params)?;
    Some(
        json!({"range": doc.lines.range(&doc.text, tok.start, tok.end), "placeholder": tok.text(&doc.text)}),
    )
}

fn rename(s: &Server, params: &Value) -> Option<Value> {
    let new_name = params["newName"].as_str()?.trim();
    if new_name.is_empty()
        || !new_name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        || !new_name.chars().all(|c| c.is_alphanumeric() || c == '_')
        || crate::parse::is_keyword(new_name, true)
    {
        return None;
    }
    let (id, _, _, syms) = rename_target(s, params)?;
    let r = s.r();
    let (refs, partial) = find_references(s, &r, id, &syms, true);
    let name = syms[0].name().trim_start_matches('~');
    let limited = s.searched.get(&(Look::Everywhere, name.to_string())) == Some(&true);
    if partial || limited {
        // A rename that misses uses breaks the build.
        return Some(
            json!({"vtcodeError": format!("'{name}' is used in too many files to rename all of them safely")}),
        );
    }
    let mut changes: HashMap<String, Vec<Value>> = HashMap::default();
    for x in refs {
        let Some(slot) = s.ix.slot(x.id) else {
            continue;
        };
        let doc = &slot.doc;
        // A destructor name keeps its tilde.
        let text = &doc.text[x.start as usize..x.end as usize];
        let replacement = if text.starts_with('~') {
            format!("~{new_name}")
        } else {
            new_name.to_string()
        };
        changes.entry(slot.uri.clone()).or_default().push(
            json!({"range": doc.lines.range(&doc.text, x.start, x.end), "newText": replacement}),
        );
    }
    Some(json!({"changes": changes}))
}

// ── Symbols ────────────────────────────────────────────────────────────

pub fn symbol_kind(k: Kind) -> u32 {
    match k {
        Kind::Namespace | Kind::NamespaceAlias => 3,
        Kind::Class => 5,
        Kind::Method => 6,
        Kind::Field => 8,
        Kind::Constructor | Kind::Destructor => 9,
        Kind::Enum => 10,
        Kind::Concept => 11,
        Kind::Function => 12,
        Kind::Variable | Kind::Local | Kind::Parameter => 13,
        Kind::Macro => 14,
        Kind::Enumerator => 22,
        Kind::Struct | Kind::Union => 23,
        Kind::Typedef | Kind::Alias | Kind::Using => 5,
        Kind::TemplateParam => 26,
    }
}

/// Owning declaration of a non-local declaration (class, namespace, enum).
fn parent_decl(doc: &Doc, d: &crate::parse::Decl) -> Option<u32> {
    let mut s = d.scope;
    while s != NONE {
        let sc = &doc.scopes[s as usize];
        if matches!(sc.kind, SK::Class | SK::Namespace | SK::Enum) && sc.owner != NONE {
            return Some(sc.owner);
        }
        s = sc.parent;
    }
    None
}

fn document_symbols(s: &Server, params: &Value) -> Option<Value> {
    let (_, doc) = s.doc(params)?;
    let mut children: HashMap<Option<u32>, Vec<u32>> = HashMap::default();
    for (i, d) in doc.decls.iter().enumerate() {
        if doc.is_local(d)
            || matches!(d.kind, Kind::Parameter | Kind::TemplateParam | Kind::Using)
            || d.has(flag::FRIEND)
        {
            continue;
        }
        if d.name.1 <= d.name.0 {
            continue;
        }
        children
            .entry(parent_decl(&doc, d))
            .or_default()
            .push(i as u32);
    }
    fn build(
        doc: &Doc,
        children: &HashMap<Option<u32>, Vec<u32>>,
        parent: Option<u32>,
        depth: u32,
    ) -> Vec<Value> {
        let Some(list) = children.get(&parent) else {
            return Vec::new();
        };
        list.iter()
            .map(|&i| {
                let d = &doc.decls[i as usize];
                let name = doc.name(d);
                let display = if d.qual.is_empty() || d.kind == Kind::Enumerator {
                    name.to_string()
                } else {
                    format!("{}::{name}", d.qual)
                };
                let detail = if d.kind.is_function() {
                    format!(
                        "{}{}",
                        d.sig,
                        if d.ty.is_empty() {
                            String::new()
                        } else {
                            format!(" -> {}", d.ty)
                        }
                    )
                } else {
                    d.ty.to_string()
                };
                let (a, b) = (d.extent.0.min(d.name.0), d.extent.1.max(d.name.1));
                let mut v = json!({
                    "name": display,
                    "detail": detail,
                    "kind": symbol_kind(d.kind),
                    "range": doc.lines.range(&doc.text, a, b),
                    "selectionRange": doc.lines.range(&doc.text, d.name.0, d.name.1),
                });
                if depth < 16 {
                    let kids = build(doc, children, Some(i), depth + 1);
                    if !kids.is_empty() {
                        v["children"] = Value::Array(kids);
                    }
                }
                v
            })
            .collect()
    }
    Some(Value::Array(build(&doc, &children, None, 0)))
}

/// Case-insensitive fuzzy score: subsequence match with bonuses for
/// prefix and word-boundary hits.
pub fn fuzzy(query: &str, name: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let q: Vec<char> = query.chars().flat_map(|c| c.to_lowercase()).collect();
    let n: Vec<char> = name.chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut prev_match = false;
    for (i, c) in n.iter().enumerate() {
        if qi < q.len() && c.to_lowercase().eq(std::iter::once(q[qi])) {
            let boundary =
                i == 0 || n[i - 1] == '_' || (c.is_uppercase() && n[i - 1].is_lowercase());
            score += if i == 0 {
                8
            } else if boundary {
                5
            } else if prev_match {
                3
            } else {
                1
            };
            if *c == query.chars().nth(qi).unwrap_or(' ') {
                score += 1;
            }
            qi += 1;
            prev_match = true;
        } else {
            prev_match = false;
        }
    }
    if qi < q.len() {
        return None;
    }
    if name.len() == query.len() {
        score += 10;
    }
    Some(score - (n.len() as i32 / 4))
}

fn workspace_symbols(s: &Server, query: &str) -> Value {
    let r = s.r();
    let mut hits: Vec<(i32, Entry)> = Vec::new();
    for (name, entries) in s.ix.all_names() {
        let Some(score) = fuzzy(query, name) else {
            continue;
        };
        for &e in entries {
            if s.ix.slot(e.doc).is_none_or(|sl| sl.builtin.is_some()) {
                continue;
            }
            hits.push((score, e));
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let mut out = Vec::new();
    for (_, e) in hits.into_iter().take(400) {
        let Some(d) = r.d(e) else { continue };
        if matches!(d.kind(), Kind::Using | Kind::Parameter) || d.decl().has(flag::FORWARD) {
            continue;
        }
        let Some(loc) = s.location_of(&d) else {
            continue;
        };
        out.push(json!({"name": d.name(), "kind": symbol_kind(d.kind()), "location": loc, "containerName": d.container()}));
        if out.len() >= 256 {
            break;
        }
    }
    Value::Array(out)
}

// ── Structure ──────────────────────────────────────────────────────────

fn folding(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc) = s.doc(params)?;
    let _ = id;
    let line = |o: u32| doc.lines.line_of(o) as u32;
    let mut out: Vec<Value> = Vec::new();
    for (i, t) in doc.toks.iter().enumerate() {
        if t.text(&doc.text) != "{" {
            continue;
        }
        let j = doc.pair[i];
        if j == u32::MAX {
            continue;
        }
        let (a, b) = (line(t.start), line(doc.toks[j as usize].start));
        if b > a {
            out.push(json!({"startLine": a, "endLine": b - 1}));
        }
    }
    // Comments: block comments and runs of line comments.
    let mut i = 0;
    while i < doc.comments.len() {
        let (a, mut b) = doc.comments[i];
        let mut j = i + 1;
        while j < doc.comments.len() {
            let (c, d) = doc.comments[j];
            let gap = &doc.text[b as usize..c as usize];
            if gap.trim().is_empty()
                && gap.matches('\n').count() <= 1
                && doc.text[c as usize..].starts_with("//")
            {
                b = d;
                j += 1;
            } else {
                break;
            }
        }
        let (la, lb) = (line(a), line(b.saturating_sub(1)));
        if lb > la {
            out.push(json!({"startLine": la, "endLine": lb, "kind": "comment"}));
        }
        i = j;
    }
    // Preprocessor branches.
    for g in &doc.pre.groups {
        for br in &g.branches {
            let a = line(doc.directives[br.dir as usize].start);
            let b = line(br.body.1);
            if b > a + 1 {
                out.push(json!({"startLine": a, "endLine": b - 1, "kind": "region"}));
            }
        }
    }
    // #pragma region
    let mut stack = Vec::new();
    for &(off, p) in &doc.pre.pragmas {
        match p {
            crate::pp::Pragma::Region => stack.push(line(off)),
            crate::pp::Pragma::EndRegion => {
                if let Some(a) = stack.pop() {
                    out.push(json!({"startLine": a, "endLine": line(off), "kind": "region"}));
                }
            }
            _ => {}
        }
    }
    // Include blocks.
    let mut run: Option<(u32, u32)> = None;
    for inc in &doc.pre.includes {
        let l = line(inc.span.0);
        run = match run {
            Some((a, b)) if l <= b + 1 => Some((a, l)),
            Some((a, b)) => {
                if b > a {
                    out.push(json!({"startLine": a, "endLine": b, "kind": "imports"}));
                }
                Some((l, l))
            }
            None => Some((l, l)),
        };
    }
    if let Some((a, b)) = run
        && b > a
    {
        out.push(json!({"startLine": a, "endLine": b, "kind": "imports"}));
    }
    Some(Value::Array(out))
}

fn selection_ranges(s: &Server, params: &Value) -> Option<Value> {
    let (_, doc) = s.doc(params)?;
    let positions = params["positions"].as_array()?;
    let mut out = Vec::new();
    for p in positions {
        let line = p["line"].as_u64()? as u32;
        let ch = p["character"].as_u64()? as u32;
        let off = doc.lines.offset(&doc.text, line, ch);
        let mut spans: Vec<(u32, u32)> = Vec::new();
        if let Some(i) = doc.token_at(off) {
            let t = doc.toks[i];
            spans.push((t.start, t.end));
        }
        // Brackets around the position: contents, then with brackets.
        for (i, t) in doc.toks.iter().enumerate() {
            if t.start > off {
                break;
            }
            if !matches!(t.text(&doc.text), "(" | "[" | "{") {
                continue;
            }
            let j = doc.pair[i];
            if j == u32::MAX {
                continue;
            }
            let close = doc.toks[j as usize];
            if close.end < off {
                continue;
            }
            if close.start > t.end {
                let inner_a = doc.toks[i + 1].start;
                let inner_b = doc.toks[(j as usize).saturating_sub(1).max(i)].end;
                if inner_b > inner_a {
                    spans.push((inner_a, inner_b));
                }
            }
            spans.push((t.start, close.end));
        }
        // Declarations and statements around it.
        for d in &doc.decls {
            let (a, b) = (d.extent.0.min(d.name.0), d.extent.1.max(d.name.1));
            if a <= off && off <= b {
                spans.push((a, b));
                // Include the leading doc comment.
                if let Some(ci) = doc.comments.iter().rposition(|c| c.1 <= a) {
                    let c = doc.comments[ci];
                    if doc.text[c.1 as usize..a as usize].trim().is_empty() {
                        spans.push((c.0, b));
                    }
                }
            }
        }
        // Lines.
        let l = doc.lines.line_of(off);
        let ls = doc.lines.start(l);
        let le = ls
            + doc
                .lines
                .text(&doc.text, l)
                .trim_end_matches(['\r', '\n'])
                .len() as u32;
        spans.push((ls, le));
        spans.push((0, doc.text.len() as u32));
        spans.retain(|&(a, b)| a <= off && off <= b);
        spans.sort_by_key(|&(a, b)| (b - a, std::cmp::Reverse(a)));
        spans.dedup();
        // Each must contain the previous.
        let mut chain: Vec<(u32, u32)> = Vec::new();
        for sp in spans {
            if chain
                .last()
                .is_none_or(|&(a, b)| sp.0 <= a && b <= sp.1 && sp != (a, b))
            {
                chain.push(sp);
            }
        }
        let mut value = Value::Null;
        for &(a, b) in chain.iter().rev() {
            let mut v = json!({"range": doc.lines.range(&doc.text, a, b)});
            if !value.is_null() {
                v["parent"] = value;
            }
            value = v;
        }
        out.push(value);
    }
    Some(Value::Array(out))
}

fn links(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc) = s.doc(params)?;
    let targets = s.ix.includes(id);
    let mut out = Vec::new();
    for (i, inc) in doc.pre.includes.iter().enumerate() {
        let Some(t) = targets.get(i).copied().flatten() else {
            continue;
        };
        let Some(slot) = s.ix.slot(t) else { continue };
        if slot.builtin.is_some() {
            continue;
        }
        let (a, b) = (
            inc.span.0 + 1,
            inc.span.1.saturating_sub(1).max(inc.span.0 + 1),
        );
        out.push(json!({"range": doc.lines.range(&doc.text, a, b), "target": slot.uri, "tooltip": crate::index::path_key(&slot.uri)}));
    }
    Some(Value::Array(out))
}

// ── Hierarchies ────────────────────────────────────────────────────────

fn hierarchy_item(s: &Server, d: &D) -> Option<Value> {
    let slot = s.ix.slot(d.id)?;
    if slot.builtin.is_some() {
        return None;
    }
    let decl = d.decl();
    let doc = &d.doc;
    let (a, b) = (
        decl.extent.0.min(decl.name.0),
        decl.extent.1.max(decl.name.1),
    );
    Some(json!({
        "name": d.name(),
        "kind": symbol_kind(decl.kind),
        "detail": d.container(),
        "uri": slot.uri,
        "range": doc.lines.range(&doc.text, a, b),
        "selectionRange": doc.lines.range(&doc.text, decl.name.0, decl.name.1),
        "data": {"uri": slot.uri, "off": decl.name.0},
    }))
}

fn item_decl(s: &Server, r: &R, item: &Value) -> Option<D> {
    let uri = item["data"]["uri"].as_str().or(item["uri"].as_str())?;
    let id = s.ix.id(uri)?;
    let off = item["data"]["off"].as_u64()? as u32;
    r.d(Entry { doc: id, off })
}

/// The function whose body contains `off`.
pub fn enclosing_function(doc: &Rc<Doc>, id: u32, off: u32) -> Option<D> {
    let mut s = doc.scope_at(off);
    while s != NONE {
        let sc = &doc.scopes[s as usize];
        if sc.kind == SK::Function && sc.owner != NONE {
            return Some(D {
                doc: doc.clone(),
                id,
                idx: sc.owner,
            });
        }
        s = sc.parent;
    }
    None
}

fn prepare_call_hierarchy(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let Target::Syms(_, syms) = s.target(id, &doc, off) else {
        return None;
    };
    let d = syms.into_iter().find(|d| d.kind().is_function())?;
    // Prefer the definition so outgoing calls have a body.
    let def = s
        .group(&r, &d)
        .into_iter()
        .find(|g| g.decl().has(flag::DEF))
        .unwrap_or(d);
    Some(json!([hierarchy_item(s, &def)?]))
}

fn incoming_calls(s: &Server, params: &Value) -> Option<Value> {
    let r = s.r();
    let d = item_decl(s, &r, &params["item"])?;
    let (refs, _) = find_references(s, &r, d.id, std::slice::from_ref(&d), false);
    let mut by_caller: Vec<(D, Vec<Value>)> = Vec::new();
    for group in refs.chunk_by(|a, b| a.id == b.id) {
        if crate::low_fuel() {
            break;
        }
        let Some(doc) = s.ix.full(group[0].id) else {
            continue;
        };
        for x in group {
            let Some(caller) = enclosing_function(&doc, x.id, x.start) else {
                continue;
            };
            let range = doc.lines.range(&doc.text, x.start, x.end);
            match by_caller.iter_mut().find(|(c, _)| c.same(&caller)) {
                Some((_, v)) => v.push(range),
                None => by_caller.push((caller, vec![range])),
            }
        }
    }
    Some(Value::Array(
        by_caller
            .into_iter()
            .filter_map(|(c, ranges)| {
                Some(json!({"from": hierarchy_item(s, &c)?, "fromRanges": ranges}))
            })
            .collect(),
    ))
}

fn outgoing_calls(s: &Server, params: &Value) -> Option<Value> {
    let r = s.r();
    let d = item_decl(s, &r, &params["item"])?;
    let doc = s.ix.full(d.id)?;
    let decl = doc.decl_at(d.decl().name.0)?.clone();
    if decl.body == NONE || !decl.has(flag::DEF) {
        return Some(json!([]));
    }
    let body = &doc.scopes[decl.body as usize];
    let (a, b) = (body.start, body.end);
    let mut by_callee: Vec<(D, Vec<Value>)> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::default();
    let _ = &mut seen_names;
    for (i, t) in doc.toks.iter().enumerate() {
        if t.start < a || t.end > b || t.kind != K::Ident {
            continue;
        }
        let next = doc.toks.get(i + 1).map_or("", |t| t.text(&doc.text));
        if next != "(" && next != "<" {
            continue;
        }
        let found = s.resolve(&r, d.id, &doc, *t);
        let Some(callee) = found.into_iter().find(|f| f.kind().is_function()) else {
            continue;
        };
        let callee = s
            .group(&r, &callee)
            .into_iter()
            .find(|g| g.decl().has(flag::DEF))
            .unwrap_or(callee);
        let range = doc.lines.range(&doc.text, t.start, t.end);
        match by_callee.iter_mut().find(|(c, _)| c.same(&callee)) {
            Some((_, v)) => v.push(range),
            None => by_callee.push((callee, vec![range])),
        }
    }
    Some(Value::Array(
        by_callee
            .into_iter()
            .filter_map(|(c, ranges)| {
                Some(json!({"to": hierarchy_item(s, &c)?, "fromRanges": ranges}))
            })
            .collect(),
    ))
}

fn prepare_type_hierarchy(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let Target::Syms(_, syms) = s.target(id, &doc, off) else {
        return None;
    };
    let d = syms.first()?;
    let rec = if d.kind().is_record() {
        r.record(&d.full_name())?
    } else {
        let mut t = r.type_of(d, &Map::default());
        while t.ptr > 0 {
            t = t.deref().unwrap();
        }
        r.record(t.name.trim_start_matches("::"))?
    };
    Some(json!([hierarchy_item(s, &rec)?]))
}

fn supertypes(s: &Server, params: &Value) -> Option<Value> {
    let r = s.r();
    let d = item_decl(s, &r, &params["item"])?;
    let out: Vec<Value> = r
        .bases_of(&d, &Map::default())
        .into_iter()
        .filter_map(|b| r.record(b.name.trim_start_matches("::")))
        .filter_map(|rec| hierarchy_item(s, &rec))
        .collect();
    Some(Value::Array(out))
}

fn subtypes(s: &Server, params: &Value) -> Option<Value> {
    let r = s.r();
    let d = item_decl(s, &r, &params["item"])?;
    let derived = s.derived();
    let out: Vec<Value> = derived
        .get(&d.full_name())
        .into_iter()
        .flatten()
        .filter_map(|e| r.d(*e))
        .filter_map(|x| hierarchy_item(s, &x))
        .collect();
    Some(Value::Array(out))
}
