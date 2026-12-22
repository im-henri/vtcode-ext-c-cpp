//! Completion and signature help.
use crate::fast::{HashMap, HashSet};
use crate::features::{fuzzy, signature};
use crate::index::Entry;
use crate::lex::K;
use crate::parse::{Doc, Kind, NONE, SK, flag};
use crate::resolve::{D, Loc, Map, R, params, pick_overload};
use crate::server::{Server, expr_start};
use crate::types::Ty;
use serde_json::{Value, json};
use std::rc::Rc;

const LIMIT: usize = 300;

fn item_kind(k: Kind) -> u32 {
    match k {
        Kind::Method => 2,
        Kind::Function => 3,
        Kind::Constructor | Kind::Destructor => 4,
        Kind::Field => 5,
        Kind::Variable | Kind::Local | Kind::Parameter => 6,
        Kind::Class | Kind::Typedef | Kind::Alias | Kind::Using => 7,
        Kind::Concept => 8,
        Kind::Namespace | Kind::NamespaceAlias => 9,
        Kind::Enum => 13,
        Kind::Enumerator => 20,
        Kind::Macro => 21,
        Kind::Struct | Kind::Union => 22,
        Kind::TemplateParam => 25,
    }
}

struct Items<'a> {
    s: &'a Server,
    r: &'a R<'a>,
    prefix: String,
    out: Vec<(String, i32, Value)>,
    seen: HashMap<String, usize>,
    /// Text after the cursor starts with `(`.
    paren_follows: bool,
    capped: bool,
    include_edit: Option<(u32, Rc<Doc>)>,
}

impl Items<'_> {
    fn push_decl(&mut self, d: &D, tier: u8, map: &Map, extra: Option<Value>) {
        let name = d.name().to_string();
        if name.is_empty()
            || name.starts_with("operator")
            || name.starts_with('~')
            || name.starts_with("__") && tier > 1
        {
            return;
        }
        let Some(score) = fuzzy(&self.prefix, &name) else {
            return;
        };
        let decl = d.decl();
        let kind = item_kind(decl.kind);
        let key = format!("{name}\u{0}{}", kind == 2 || kind == 3);
        if let Some(&i) = self.seen.get(&key) {
            // Overloads collapse into one item.
            let item = &mut self.out[i].2;
            let n = item["data"]["overloads"].as_u64().unwrap_or(1) + 1;
            item["data"]["overloads"] = json!(n);
            item["labelDetails"]["description"] = json!(format!("+{} overloads", n - 1));
            return;
        }
        if self.out.len() >= LIMIT * 4 {
            self.capped = true;
            return;
        }
        let detail = match decl.kind {
            k if k.is_function() => {
                let ret = if decl.ty.is_empty() {
                    String::new()
                } else {
                    Ty::parse(&decl.ty).subst(map).display()
                };
                format!("{ret} {name}{}", decl.sig).trim().to_string()
            }
            k if k.is_value() => {
                if decl.ty.contains("auto") || !map.is_empty() {
                    self.r.type_of(d, map).display()
                } else {
                    decl.ty.to_string()
                }
            }
            _ => signature(self.r, d, map)
                .lines()
                .last()
                .unwrap_or("")
                .to_string(),
        };
        let mut item = json!({"label": name, "kind": kind, "detail": detail, "sortText": format!("{tier}{:05}", 50_000 - score.clamp(-40_000, 40_000)), "data": {}});
        if decl.kind.is_function() && !self.paren_follows {
            let ps = params(&decl.sig);
            let needs_targs = decl.has(flag::TEMPLATE)
                && !decl.tparams.is_empty()
                && crate::types::template_params(&decl.tparams)
                    .first()
                    .is_some_and(|(t, _)| !decl.sig.contains(t.as_str()));
            let targs = if needs_targs { "<$1>" } else { "" };
            let text = if ps.is_empty() && !decl.sig.contains("...") {
                format!("{name}{targs}()$0")
            } else {
                format!("{name}{targs}(${{{}}})$0", if needs_targs { 2 } else { 1 })
            };
            item["insertText"] = json!(text);
            item["insertTextFormat"] = json!(2);
        }
        if decl.has(flag::DEPRECATED) {
            item["tags"] = json!([1]);
        }
        if let Some(c) = d
            .container()
            .split("::")
            .last()
            .filter(|c| !c.is_empty() && !d.doc.is_local(decl))
        {
            item["labelDetails"] = json!({"description": c});
        }
        if let Some(e) = extra {
            item["additionalTextEdits"] = e;
        }
        self.seen.insert(key, self.out.len());
        self.out.push((name, score, item));
    }

    fn push_plain(
        &mut self,
        label: &str,
        kind: u32,
        tier: u8,
        detail: &str,
        snippet: Option<&str>,
    ) {
        let Some(score) = fuzzy(&self.prefix, label) else {
            return;
        };
        let key = format!("{label}\u{0}kw");
        if self.seen.contains_key(&key) {
            return;
        }
        let mut item = json!({"label": label, "kind": kind, "sortText": format!("{tier}{:05}", 50_000 - score)});
        if !detail.is_empty() {
            item["detail"] = json!(detail);
        }
        if let Some(sn) = snippet {
            item["insertText"] = json!(sn);
            item["insertTextFormat"] = json!(2);
        }
        self.seen.insert(key, self.out.len());
        self.out.push((label.to_string(), score, item));
    }

    fn finish(mut self) -> Value {
        self.out.sort_by(|a, b| {
            a.2["sortText"]
                .as_str()
                .cmp(&b.2["sortText"].as_str())
                .then(a.0.cmp(&b.0))
        });
        let capped = self.capped || self.out.len() > LIMIT;
        self.out.truncate(LIMIT);
        // Documentation for the best matches.
        let _ = &self.include_edit;
        json!({"isIncomplete": capped, "items": self.out.into_iter().map(|x| x.2).collect::<Vec<_>>()})
    }
}

const C_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_Bool",
    "_Static_assert",
    "_Alignof",
    "_Generic",
];
const CPP_KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "bool",
    "catch",
    "class",
    "concept",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "co_await",
    "co_return",
    "co_yield",
    "decltype",
    "delete",
    "dynamic_cast",
    "explicit",
    "export",
    "false",
    "friend",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "nullptr",
    "operator",
    "override",
    "final",
    "private",
    "protected",
    "public",
    "reinterpret_cast",
    "requires",
    "static_assert",
    "static_cast",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typeid",
    "typename",
    "using",
    "virtual",
    "wchar_t",
    "char8_t",
    "char16_t",
    "char32_t",
];

const SNIPPETS: &[(&str, &str, &str)] = &[
    (
        "for",
        "for (int ${1:i} = 0; ${1:i} < ${2:n}; ++${1:i}) {\n\t$0\n}",
        "for loop",
    ),
    (
        "forr",
        "for (auto& ${1:item} : ${2:items}) {\n\t$0\n}",
        "range-based for (C++)",
    ),
    ("if", "if (${1:condition}) {\n\t$0\n}", "if statement"),
    ("while", "while (${1:condition}) {\n\t$0\n}", "while loop"),
    (
        "switch",
        "switch (${1:value}) {\ncase ${2:0}:\n\t$0\n\tbreak;\ndefault:\n\tbreak;\n}",
        "switch statement",
    ),
    (
        "struct",
        "struct ${1:Name} {\n\t$0\n};",
        "struct definition",
    ),
    (
        "class",
        "class ${1:Name} {\npublic:\n\t${1:Name}();\n\t$0\n};",
        "class definition (C++)",
    ),
    (
        "main",
        "int main(int argc, char** argv) {\n\t$0\n\treturn 0;\n}",
        "main function",
    ),
    (
        "namespace",
        "namespace ${1:name} {\n\n$0\n\n} // namespace ${1:name}",
        "namespace (C++)",
    ),
    (
        "try",
        "try {\n\t$0\n} catch (const std::exception& e) {\n}",
        "try/catch (C++)",
    ),
];

const DIRECTIVES: &[(&str, &str)] = &[
    ("include", "include ${1|<>,\"\"|}"),
    ("include <>", "include <$0>"),
    ("include \"\"", "include \"$0\""),
    ("define", "define ${1:NAME} $0"),
    ("ifdef", "ifdef ${1:NAME}\n$0\n#endif"),
    ("ifndef", "ifndef ${1:NAME}\n$0\n#endif"),
    ("if", "if ${1:condition}\n$0\n#endif"),
    ("elif", "elif ${1:condition}"),
    ("else", "else"),
    ("endif", "endif"),
    ("undef", "undef ${1:NAME}"),
    ("pragma once", "pragma once"),
    ("pragma region", "pragma region ${1:name}"),
    ("pragma endregion", "pragma endregion"),
    ("error", "error ${1:message}"),
    ("warning", "warning ${1:message}"),
    ("line", "line ${1:number}"),
];

pub fn completion(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    let line = doc.lines.line_of(off);
    let line_start = doc.lines.start(line);
    let before = &doc.text[line_start as usize..off as usize];
    let after = &doc.text[off as usize..];
    // Directives and includes.
    let trimmed = before.trim_start();
    if let Some(rest) = trimmed.strip_prefix('#') {
        let rest_t = rest.trim_start();
        if let Some(path_part) = rest_t
            .strip_prefix("include")
            .or_else(|| rest_t.strip_prefix("import"))
        {
            return Some(include_completion(s, id, &doc, off, path_part, after));
        }
        if rest_t.chars().all(|c| c.is_alphanumeric() || c == '_') {
            let mut items = Items {
                s,
                r: &r,
                prefix: rest_t.to_string(),
                out: Vec::new(),
                seen: HashMap::default(),
                paren_follows: false,
                capped: false,
                include_edit: None,
            };
            for (label, snippet) in DIRECTIVES {
                items.push_plain(label, 14, 0, "", Some(snippet));
            }
            return Some(items.finish());
        }
        // Inside a directive: macro names (`#ifdef X`, `#if defined(X)`).
        let prefix = ident_prefix(before);
        let mut items = Items {
            s,
            r: &r,
            prefix: prefix.to_string(),
            out: Vec::new(),
            seen: HashMap::default(),
            paren_follows: false,
            capped: false,
            include_edit: None,
        };
        add_macros(&mut items, id);
        return Some(items.finish());
    }
    // Comments and strings: nothing.
    if in_comment_or_string(&doc, off) {
        return Some(json!({"isIncomplete": false, "items": []}));
    }
    let prefix = ident_prefix(before);
    let p0 = off - prefix.len() as u32;
    let paren_follows = after.trim_start().starts_with('(');
    let mut items = Items {
        s,
        r: &r,
        prefix: prefix.to_string(),
        out: Vec::new(),
        seen: HashMap::default(),
        paren_follows,
        capped: false,
        include_edit: None,
    };
    // What precedes the identifier being typed.
    let pre = doc.text[..p0 as usize].trim_end();
    let loc = Loc {
        id,
        doc: doc.clone(),
        off: p0,
    };
    if pre.ends_with('.') || pre.ends_with("->") {
        let arrow = pre.ends_with("->");
        let op_end = pre.len() as u32;
        let op_start = op_end - if arrow { 2 } else { 1 };
        // Token index of the operator.
        let ti = doc.tok_index(op_start)?;
        let start = expr_start(&doc, ti);
        let a = doc.toks[start].start;
        if a >= op_start {
            return Some(items.finish());
        }
        let text = &doc.text[a as usize..op_start as usize];
        let oloc = Loc {
            off: a,
            ..loc.clone()
        };
        let mut t = r.eval(text, &oloc)?;
        let mut fix: Option<Value> = None;
        if arrow {
            t = if t.ptr > 0 {
                t.deref().unwrap()
            } else {
                r.call_member(&t.value_type(), "operator->", 0)
                    .map(|p| p.deref().unwrap_or(p))?
            };
        } else if t.ptr > 0 {
            // `.` on a pointer: complete members and replace `.` with `->`.
            t = t.deref().unwrap();
            fix = Some(
                json!([{"range": doc.lines.range(&doc.text, op_start, op_end), "newText": "->"}]),
            );
        }
        member_items(&mut items, &r, &t, &loc, fix);
        return Some(items.finish());
    }
    if pre.ends_with("::") {
        let qual_end = pre.len() - 2;
        let qual = qualifier_text(&doc.text[..qual_end]);
        scope_items(&mut items, &r, qual, &loc);
        return Some(items.finish());
    }
    // A member function name being defined out of line, or a plain name.
    scope_chain_items(&mut items, &r, id, &doc, &loc);
    let cpp = doc.cpp;
    for k in C_KEYWORDS
        .iter()
        .chain(if cpp { CPP_KEYWORDS.iter() } else { [].iter() })
    {
        items.push_plain(k, 14, 5, "", None);
    }
    if !prefix.is_empty() {
        for (label, snippet, detail) in SNIPPETS {
            if !cpp && (detail.contains("C++")) {
                continue;
            }
            items.push_plain(label, 15, 6, detail, Some(snippet));
        }
    }
    if prefix.len() >= 3 {
        unincluded_items(&mut items, &r, id, &doc);
    }
    Some(items.finish())
}

fn ident_prefix(before: &str) -> &str {
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()
        .map_or(before.len(), |(i, _)| i);
    &before[start..]
}

fn in_comment_or_string(doc: &Doc, off: u32) -> bool {
    let i = doc.comments.partition_point(|c| c.1 < off);
    if let Some(c) = doc.comments.get(i)
        && c.0 < off
        && off <= c.1
    {
        // A line comment ends at the newline; being at its end is inside.
        return true;
    }
    if let Some(t) = doc.token_at(off).map(|i| doc.toks[i])
        && matches!(t.kind, K::Str | K::Char)
        && t.start < off
        && off < t.end
    {
        return true;
    }
    false
}

/// The qualifier before `::`, e.g. `std::chrono` or `Foo<int>`.
fn qualifier_text(text: &str) -> &str {
    let b = text.as_bytes();
    let mut i = b.len();
    let mut depth = 0;
    while i > 0 {
        let c = b[i - 1];
        match c {
            b'>' => depth += 1,
            b'<' if depth > 0 => depth -= 1,
            b':' if i >= 2 && b[i - 2] == b':' => {
                i -= 1;
            }
            _ if depth > 0 => {}
            _ if c.is_ascii_alphanumeric() || c == b'_' => {}
            _ => break,
        }
        i -= 1;
    }
    &text[i..]
}

fn member_items(items: &mut Items, r: &R, t: &Ty, loc: &Loc, fix: Option<Value>) {
    let inside = r.enclosing_class(loc);
    let rec_name = t.name.trim_start_matches("::").to_string();
    for (d, map, depth) in r.all_members(&t.value_type()) {
        let decl = d.decl();
        if matches!(
            decl.kind,
            Kind::Constructor | Kind::Destructor | Kind::Using
        ) || decl.has(flag::FRIEND)
        {
            continue;
        }
        // Private members are visible only inside the class.
        if decl.access != crate::parse::Access::Public
            && inside.as_deref() != Some(rec_name.as_str())
            && decl.access == crate::parse::Access::Private
        {
            continue;
        }
        if decl.kind.is_type() && decl.kind != Kind::Enum {
            continue;
        }
        items.push_decl(&d, 1 + depth.min(3), &map, fix.clone());
    }
}

fn scope_items(items: &mut Items, r: &R, qual: &str, loc: &Loc) {
    let qual = crate::server::strip_template_args(qual);
    let qual_trim = qual.trim_start_matches("::");
    let full = if qual.is_empty() || qual == "::" {
        Some(String::new())
    } else {
        let found = r.qualified(&qual, loc);
        found
            .iter()
            .find(|d| {
                matches!(d.kind(), Kind::Namespace | Kind::NamespaceAlias) || d.kind().is_type()
            })
            .and_then(|d| match d.kind() {
                Kind::NamespaceAlias => r.namespace(&d.decl().ty, &d.loc()),
                Kind::Typedef | Kind::Alias => {
                    let t = r.canon(&Ty::parse(&d.decl().ty), &d.loc(), &Map::default());
                    Some(t.name.trim_start_matches("::").to_string())
                }
                _ => Some(d.full_name()),
            })
    };
    let Some(full) = full.or_else(|| Some(qual_trim.to_string())) else {
        return;
    };
    let mut seen_full = HashSet::default();
    let mut stack = vec![full.clone()];
    let mut depth = 0u8;
    while let Some(c) = stack.pop() {
        if !seen_full.insert(c.clone()) || depth > 8 {
            continue;
        }
        let entries: Vec<Entry> = items
            .s
            .ix
            .members
            .get(c.as_str())
            .cloned()
            .unwrap_or_default();
        for e in entries {
            let Some(d) = r.d(e) else { continue };
            if matches!(d.kind(), Kind::Using | Kind::Macro)
                || d.decl().has(flag::FORWARD) && !items.prefix.is_empty() && false
            {
                continue;
            }
            items.push_decl(&d, 1 + depth.min(3), &Map::default(), None);
        }
        // Base class members for `Derived::`.
        for b in r.bases(&c) {
            stack.push(b.name.trim_start_matches("::").to_string());
        }
        depth += 1;
    }
    // `std::` also offers the C library.
    if full == "std" && items.prefix.len() >= 2 {
        let entries: Vec<Entry> = items.s.ix.members_of("").copied().collect();
        for e in entries {
            if items.s.ix.slot(e.doc).is_some_and(|s| s.builtin.is_some())
                && let Some(d) = r.d(e)
                && d.kind() != Kind::Macro
            {
                items.push_decl(&d, 3, &Map::default(), None);
            }
        }
    }
}

fn scope_chain_items(items: &mut Items, r: &R, id: u32, doc: &Rc<Doc>, loc: &Loc) {
    let closure = items.s.ix.closure(id);
    let mut s = doc.scope_at(loc.off);
    let mut namespaces: Vec<String> = Vec::new();
    let mut class: Option<String> = None;
    while s != NONE {
        let sc = &doc.scopes[s as usize];
        let local = matches!(
            sc.kind,
            SK::Function | SK::Block | SK::Lambda | SK::Template
        );
        if local || sc.kind == SK::Class {
            for &di in &sc.decls {
                let d = &doc.decls[di as usize];
                if local && d.name.0 > loc.off && d.kind != Kind::Parameter {
                    continue;
                }
                let dd = D {
                    doc: doc.clone(),
                    id,
                    idx: di,
                };
                items.push_decl(&dd, 0, &Map::default(), None);
            }
        }
        match sc.kind {
            SK::Class if class.is_none() => class = Some(doc.container(s)),
            SK::Function
                if sc.owner != NONE
                    && !doc.decls[sc.owner as usize].qual.is_empty()
                    && class.is_none() =>
            {
                class = r.enclosing_class(loc);
            }
            SK::Namespace | SK::File => {
                // `namespace a::b::c {` also opens `a::b` and `a`.
                let mut c = doc.container(s);
                loop {
                    namespaces.push(c.clone());
                    match c.rfind("::") {
                        Some(i) => c.truncate(i),
                        None => break,
                    }
                }
            }
            _ => {}
        }
        for (i, u) in sc.usings.iter().enumerate() {
            if let Some(ns) = r.using_target(loc, s, i, u) {
                namespaces.push(ns);
            }
        }
        s = sc.parent;
    }
    if let Some(c) = class {
        for (d, map, depth) in r.all_members(&Ty::named(&format!("::{c}"))) {
            if matches!(d.kind(), Kind::Constructor | Kind::Destructor) {
                continue;
            }
            items.push_decl(&d, 1 + depth.min(2), &map, None);
        }
    }
    let mut seen = HashSet::default();
    namespaces.retain(|n| seen.insert(n.clone()));
    for ns in namespaces {
        let entries: Vec<Entry> = items
            .s
            .ix
            .members
            .get(ns.as_str())
            .cloned()
            .unwrap_or_default();
        let global = ns.is_empty();
        for e in entries {
            // Global names only from included files.
            if global && !closure.contains(&e.doc) {
                continue;
            }
            if !global && items.prefix.is_empty() && !closure.contains(&e.doc) {
                continue;
            }
            let Some(d) = r.d(e) else { continue };
            if matches!(d.kind(), Kind::Using) || d.decl().has(flag::FRIEND) {
                continue;
            }
            let tier = if e.doc == id { 2 } else { 3 };
            items.push_decl(&d, tier, &Map::default(), None);
        }
    }
    add_macros(items, id);
}

fn add_macros(items: &mut Items, id: u32) {
    let closure = items.s.ix.closure(id);
    let r = items.r;
    for &did in closure.iter() {
        let Some(slot) = items.s.ix.slot(did) else {
            continue;
        };
        let doc = slot.doc.clone();
        for m in &doc.pre.macros {
            if m.guard {
                continue;
            }
            let Some(i) = doc.decl_index_at(m.name.0) else {
                continue;
            };
            let d = D {
                doc: doc.clone(),
                id: did,
                idx: i,
            };
            items.push_decl(&d, 4, &Map::default(), None);
        }
    }
    let _ = r;
}

/// Workspace and standard library names from files not yet included, with
/// an edit that adds the include.
fn unincluded_items(items: &mut Items, r: &R, id: u32, doc: &Rc<Doc>) {
    let closure = items.s.ix.closure(id);
    let mut added = 0;
    let prefix = items.prefix.clone();
    let names: Vec<(Box<str>, Vec<Entry>)> = items
        .s
        .ix
        .all_names()
        .filter(|(n, _)| n.len() >= prefix.len() && n[..prefix.len()].eq_ignore_ascii_case(&prefix))
        .map(|(n, v)| (n.into(), v.copied().collect()))
        .take(400)
        .collect();
    for (_, entries) in names {
        for e in entries {
            if closure.contains(&e.doc) || added > 60 {
                continue;
            }
            let Some(d) = r.d(e) else { continue };
            let c = d.container();
            // Top-level names and std:: names only.
            if !(c.is_empty() || c == "std")
                || matches!(d.kind(), Kind::Using | Kind::Macro) && !c.is_empty()
                || d.decl().has(flag::FORWARD)
            {
                continue;
            }
            let Some(header) = crate::check::include_spelling(items.s, id, e.doc) else {
                continue;
            };
            let edit = crate::check::include_edit(doc, &header);
            let before = items.out.len();
            items.push_decl(&d, 7, &Map::default(), Some(json!([edit])));
            if items.out.len() > before {
                let item = &mut items.out.last_mut().unwrap().2;
                let label = if c == "std" {
                    format!("std::{}", d.name())
                } else {
                    d.name().to_string()
                };
                item["labelDetails"] = json!({"description": format!("#include {header}")});
                if c == "std" && !uses_namespace_std(doc) {
                    item["insertText"] = json!(
                        label.clone()
                            + &if d.kind().is_function() {
                                "($1)$0".to_string()
                            } else {
                                String::new()
                            }
                    );
                    item["insertTextFormat"] = json!(2);
                    item["filterText"] = json!(d.name());
                }
                added += 1;
            }
        }
    }
}

fn uses_namespace_std(doc: &Doc) -> bool {
    doc.scopes
        .iter()
        .any(|s| s.usings.iter().any(|u| &**u == "std"))
}

fn include_completion(s: &Server, id: u32, doc: &Doc, off: u32, part: &str, after: &str) -> Value {
    let part_t = part.trim_start();
    let (angled, typed) = match part_t.chars().next() {
        Some('<') => (true, &part_t[1..]),
        Some('"') => (false, &part_t[1..]),
        _ => (true, ""),
    };
    if part_t.is_empty() {
        return json!({"isIncomplete": false, "items": [
            {"label": "<>", "kind": 15, "insertText": " <$0>", "insertTextFormat": 2},
            {"label": "\"\"", "kind": 15, "insertText": " \"$0\"", "insertTextFormat": 2}]});
    }
    let typed_start = off - typed.len() as u32;
    let close = if angled { '>' } else { '"' };
    let has_close = after.starts_with(close);
    let (dir_part, _) = match typed.rfind('/') {
        Some(i) => (&typed[..=i], &typed[i + 1..]),
        None => ("", typed),
    };
    // Sorted, so the reply is the same from run to run.
    let mut paths: std::collections::BTreeSet<String> = Default::default();
    let cur =
        s.ix.slot(id)
            .map(|sl| sl.dir().to_string())
            .unwrap_or_default();
    let mut roots: Vec<String> = Vec::new();
    if !angled {
        roots.push(cur.clone());
    }
    if let Some(slot) = s.ix.slot(id) {
        roots.extend(s.ix.include_dirs(slot).iter().cloned());
    }
    // Conventional include folders next to this file's ancestors.
    let mut d = cur.as_str();
    for _ in 0..4 {
        let Some((p, _)) = d.rsplit_once('/') else {
            break;
        };
        for sub in ["include", "inc", "src"] {
            roots.push(format!("{p}/{sub}"));
        }
        roots.push(p.to_string());
        d = p;
    }
    if angled {
        for name in s.ix.builtin.keys() {
            paths.insert(name.to_string());
        }
    }
    let loaded = s.ix.workspace_docs().map(|(_, slot)| slot.key.as_str());
    for key in loaded.chain(s.ix.headers.iter().map(String::as_str)) {
        let name = key.rsplit('/').next().unwrap_or(key);
        let header = name.rsplit_once('.').is_none_or(|(_, e)| {
            matches!(
                e,
                "h" | "hpp" | "hh" | "hxx" | "h++" | "inl" | "ipp" | "tpp" | "inc"
            )
        });
        if !header {
            continue;
        }
        for root in &roots {
            if let Some(rel) = key
                .strip_prefix(root.as_str())
                .and_then(|r| r.strip_prefix('/'))
                && rel.split('/').count() <= 4
            {
                paths.insert(rel.to_string());
            }
        }
    }
    let mut items = Vec::new();
    let mut seen = HashSet::default();
    let lower_dir = dir_part.to_ascii_lowercase();
    for p in paths {
        if !p.to_ascii_lowercase().starts_with(&lower_dir) {
            continue;
        }
        let rest = &p[dir_part.len()..];
        // Offer the next path component: a folder or a file.
        let (label, is_dir) = match rest.find('/') {
            Some(i) => (&rest[..=i], true),
            None => (rest, false),
        };
        if !seen.insert(label.to_string()) {
            continue;
        }
        let full = format!("{dir_part}{label}");
        let new_text = if is_dir || has_close {
            full.clone()
        } else {
            format!("{full}{close}")
        };
        let mut item = json!({
            "label": label,
            "kind": if is_dir { 19 } else { 17 },
            "filterText": full,
            "sortText": format!("{}{}", if is_dir { 1 } else { 0 }, label),
            "textEdit": {"range": doc.lines.range(&doc.text, typed_start, off), "newText": new_text},
        });
        if is_dir {
            item["command"] =
                json!({"title": "Suggest", "command": "editor.action.triggerSuggest"});
        }
        items.push(item);
        if items.len() >= 500 {
            break;
        }
    }
    json!({"isIncomplete": false, "items": items})
}

// ── Signature help ─────────────────────────────────────────────────────

pub fn signature_help(s: &Server, params: &Value) -> Option<Value> {
    let (id, doc, off) = s.at(params)?;
    let r = s.r();
    // Innermost unclosed `(` before the cursor.
    let end = doc.toks.partition_point(|t| t.end <= off);
    let mut depth = 0i32;
    let mut commas = 0u32;
    let mut open = None;
    let mut i = end;
    while i > 0 {
        i -= 1;
        let t = doc.toks[i].text(&doc.text);
        match t {
            ")" | "]" | "}" => depth += 1,
            "(" | "[" | "{" if depth > 0 => depth -= 1,
            "(" => {
                open = Some(i);
                break;
            }
            "{" | "[" => {
                // Brace initialization `Point{1, 2}` acts like a call.
                if t == "{" && i > 0 && doc.toks[i - 1].kind == K::Ident {
                    open = Some(i);
                    break;
                }
                return None;
            }
            "," if depth == 0 => commas += 1,
            ";" if depth == 0 => return None,
            _ => {}
        }
        if end - i > 4000 {
            return None;
        }
    }
    let open = open?;
    if open == 0 {
        return None;
    }
    // The callee: an identifier, possibly with template arguments.
    let mut ci = open - 1;
    if doc.toks[ci].text(&doc.text) == ">" {
        let mut d = 0;
        loop {
            match doc.toks[ci].text(&doc.text) {
                ">" => d += 1,
                "<" => {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                _ => {}
            }
            if ci == 0 {
                return None;
            }
            ci -= 1;
        }
        ci = ci.checked_sub(1)?;
    }
    let callee = doc.toks[ci];
    if callee.kind != K::Ident {
        return None;
    }
    let mut found = s.resolve(&r, id, &doc, callee);
    let mut map = Map::default();
    // Object member call: instantiate with the object's binding.
    if ci > 0 && matches!(doc.toks[ci - 1].text(&doc.text), "." | "->") {
        let start = expr_start(&doc, ci - 1);
        let a = doc.toks[start].start;
        let text = &doc.text[a as usize..doc.toks[ci - 1].start as usize];
        let loc = Loc {
            id,
            doc: doc.clone(),
            off: a,
        };
        if let Some(mut t) = r.eval(text, &loc) {
            if doc.toks[ci - 1].text(&doc.text) == "->" {
                t = t.deref().unwrap_or_default();
            }
            let (ms, m) = r.members_named(&t.value_type(), callee.text(&doc.text));
            if !ms.is_empty() {
                found = ms;
                map = m;
            }
        }
    }
    // A type: its constructors. A variable of class type: operator().
    let mut funcs: Vec<D> = found
        .iter()
        .filter(|d| d.kind().is_function())
        .cloned()
        .collect();
    if funcs.is_empty()
        && let Some(d) = found.first()
    {
        if d.kind().is_record() || matches!(d.kind(), Kind::Typedef | Kind::Alias) {
            let t = r.canon(&Ty::named(&d.full_name()), &d.loc(), &Map::default());
            if let Some((rec, m)) = r.record_of(&t) {
                funcs = r
                    .in_container(&rec.full_name(), rec.name())
                    .into_iter()
                    .filter(|c| c.kind() == Kind::Constructor)
                    .collect();
                map = m;
            }
        } else if d.kind().is_value() {
            let t = r.type_of(d, &Map::default());
            let (ms, m) = r.members_named(&t.value_type(), "operator()");
            funcs = ms;
            map = m;
        } else if d.kind() == Kind::Macro {
            return macro_signature(d, commas);
        }
    }
    if funcs.is_empty() {
        return None;
    }
    let mut seen = HashSet::default();
    funcs.retain(|f| seen.insert(crate::features::normalize_sig(&f.decl().sig)));
    let active_sig = funcs
        .iter()
        .position(|f| {
            let (min, max) = crate::resolve::arity(&f.decl().sig);
            (commas as usize) < max && min <= commas as usize + 1 || max == usize::MAX
        })
        .or_else(|| {
            pick_overload(&funcs, commas as usize + 1, false)
                .and_then(|p| funcs.iter().position(|f| f.same(&p)))
        })
        .unwrap_or(0);
    let sigs: Vec<Value> = funcs.iter().map(|f| signature_info(&r, f, &map)).collect();
    Some(json!({"signatures": sigs, "activeSignature": active_sig, "activeParameter": commas}))
}

fn signature_info(r: &R, f: &D, map: &Map) -> Value {
    let decl = f.decl();
    let mut label = String::new();
    if !decl.ty.is_empty() && f.kind() != Kind::Constructor {
        let ret = if map.is_empty() {
            decl.ty.to_string()
        } else {
            Ty::parse(&decl.ty).subst(map).display()
        };
        label.push_str(&ret);
        label.push(' ');
    }
    label.push_str(f.name());
    label.push('(');
    let mut ps = Vec::new();
    for (i, p) in params(&decl.sig).into_iter().enumerate() {
        if i > 0 {
            label.push_str(", ");
        }
        let text = if map.is_empty() {
            p.text.clone()
        } else {
            let t = Ty::parse(&p.ty).subst(map).display();
            let mut x = if p.name.is_empty() {
                t
            } else {
                format!("{t} {}", p.name)
            };
            if p.default
                && let Some(eq) = p.text.find('=')
            {
                x.push_str(" =");
                x.push_str(&p.text[eq + 1..]);
            }
            x
        };
        let a = label.encode_utf16().count();
        label.push_str(&text);
        let b = label.encode_utf16().count();
        ps.push(json!({"label": [a, b]}));
    }
    label.push(')');
    if !decl.quals.is_empty() {
        label.push(' ');
        label.push_str(&decl.quals);
    }
    let mut v = json!({"label": label, "parameters": ps});
    if let Some(c) = f.doc.doc_comment(decl) {
        v["documentation"] = json!({"kind": "markdown", "value": c});
    }
    let _ = r;
    v
}

fn macro_signature(d: &D, commas: u32) -> Option<Value> {
    let doc = &d.doc;
    let m = doc
        .pre
        .macros
        .iter()
        .find(|m| m.name.0 == d.decl().name.0)?;
    let ps = m.params.as_ref()?;
    let mut label = format!("{}(", d.name());
    let mut parts = Vec::new();
    for (i, p) in ps
        .iter()
        .chain(m.variadic.then(|| "...".to_string()).iter())
        .enumerate()
    {
        if i > 0 {
            label.push_str(", ");
        }
        let a = label.encode_utf16().count();
        label.push_str(p);
        parts.push(json!({"label": [a, label.encode_utf16().count()]}));
    }
    label.push(')');
    Some(
        json!({"signatures": [{"label": label, "parameters": parts}], "activeSignature": 0, "activeParameter": commas}),
    )
}
